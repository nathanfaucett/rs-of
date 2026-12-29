use std::{
    ops::{Bound, RangeBounds},
    sync::Arc,
};

use async_stream::stream;
use btree::{BTree, BTreeRead, BTreeResult, BTreeTransaction};
use futures::{Stream, StreamExt};
use redb::Database;

use crate::{Bytes, RedbBTree, RedbBTreeTransaction};

#[derive(Clone, Debug)]
pub struct RedbByteBTree(RedbBTree<Bytes, Vec<u8>>);

impl RedbByteBTree {
    /// Subscribes to successfully committed storage changes.
    #[must_use]
    pub fn subscribe_changes(&self) -> btree::ChangeSubscription {
        self.0.subscribe_changes()
    }

    /// Shares the commit signal for clones of this table handle.
    #[must_use]
    pub fn change_signal(&self) -> btree::ChangeSignal {
        self.0.change_signal()
    }

    /// Keeps only physical keys that represent changes relevant to this table's consumers.
    #[must_use]
    pub fn with_invalidation_filter(self, filter: fn(&[u8]) -> bool) -> Self {
        Self(self.0.with_invalidation_filter(filter))
    }

    pub fn with_admission(
        db: Arc<Database>,
        name: impl Into<String>,
        admission: Arc<async_lock::Mutex<()>>,
    ) -> Self {
        Self(RedbBTree::with_admission(db, name, admission))
    }

    pub fn new(db: Arc<Database>, name: impl Into<String>) -> Self {
        Self(RedbBTree::new(db, name))
    }
}

fn byte_bounds<R: RangeBounds<Vec<u8>>>(range: R) -> (Bound<Bytes>, Bound<Bytes>) {
    let convert = |bound: Bound<&Vec<u8>>| match bound {
        Bound::Included(key) => Bound::Included(Bytes(key.clone())),
        Bound::Excluded(key) => Bound::Excluded(Bytes(key.clone())),
        Bound::Unbounded => Bound::Unbounded,
    };
    (convert(range.start_bound()), convert(range.end_bound()))
}

fn byte_range<T: BTreeRead<Bytes, Vec<u8>>>(
    tree: &T,
    range: impl RangeBounds<Vec<u8>>,
) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>> + Send {
    tree.range(byte_bounds(range))
        .map(|entry| entry.map(|(key, value)| (key.0, value)))
}

impl BTreeRead<Vec<u8>, Vec<u8>> for RedbByteBTree {
    async fn get(&self, key: &Vec<u8>) -> BTreeResult<Option<Vec<u8>>> {
        self.0.get(&Bytes(key.clone())).await
    }

    fn range<R>(&self, range: R) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>> + Send
    where
        R: RangeBounds<Vec<u8>> + Send,
    {
        byte_range(&self.0, range)
    }
}

struct ByteSnapshot<T>(T);

impl BTree<Vec<u8>, Vec<u8>> for RedbByteBTree {
    type Transaction = RedbByteBTreeTransaction;

    async fn read_snapshot(&self) -> BTreeResult<impl BTreeRead<Vec<u8>, Vec<u8>>> {
        Ok(ByteSnapshot(self.0.read_snapshot().await?))
    }

    async fn transaction(&self) -> BTreeResult<Self::Transaction> {
        Ok(RedbByteBTreeTransaction(self.0.transaction().await?))
    }
}

#[derive(Debug)]
pub struct RedbByteBTreeTransaction(RedbBTreeTransaction<Bytes, Vec<u8>>);

impl RedbByteBTreeTransaction {
    /// Sets the cumulative native read budget.
    ///
    /// # Errors
    ///
    /// Returns an error when the budget has already been set.
    pub const fn set_read_limits(&mut self, entries: usize, bytes: usize) -> BTreeResult<()> {
        self.0.set_read_limits(entries, bytes)
    }
}

impl BTreeRead<Vec<u8>, Vec<u8>> for RedbByteBTreeTransaction {
    async fn get(&self, key: &Vec<u8>) -> BTreeResult<Option<Vec<u8>>> {
        self.0.get(&Bytes(key.clone())).await
    }

    fn range<R>(&self, range: R) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>> + Send
    where
        R: RangeBounds<Vec<u8>> + Send,
    {
        byte_range(&self.0, range)
    }
}

impl<T> BTreeRead<Vec<u8>, Vec<u8>> for ByteSnapshot<T>
where
    T: BTreeRead<Bytes, Vec<u8>>,
{
    async fn get(&self, key: &Vec<u8>) -> BTreeResult<Option<Vec<u8>>> {
        self.0.get(&Bytes(key.clone())).await
    }

    fn range<R>(&self, range: R) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>> + Send
    where
        R: RangeBounds<Vec<u8>> + Send,
    {
        byte_range(&self.0, range)
    }
}

impl BTreeTransaction<Vec<u8>, Vec<u8>> for RedbByteBTreeTransaction {
    async fn insert(&mut self, key: Vec<u8>, value: Vec<u8>) -> BTreeResult<()> {
        self.0.insert(Bytes(key), value).await
    }

    async fn update<F>(&mut self, key: Vec<u8>, update_fn: F) -> BTreeResult<Option<()>>
    where
        F: FnOnce(&mut Vec<u8>) -> BTreeResult<()> + Send,
    {
        self.0.update(Bytes(key), update_fn).await
    }

    async fn remove(&mut self, key: &Vec<u8>) -> BTreeResult<Option<Vec<u8>>> {
        self.0.remove(&Bytes(key.clone())).await
    }

    fn remove_range<R>(
        &mut self,
        range: R,
    ) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>> + Send
    where
        R: RangeBounds<Vec<u8>> + Send,
    {
        let entries = self.0.remove_range(byte_bounds(range));
        stream! {
            futures::pin_mut!(entries);
            while let Some(entry) = futures::StreamExt::next(&mut entries).await {
                yield entry.map(|(key, value)| (key.0, value));
            }
        }
    }

    async fn commit(self) -> BTreeResult<()> {
        self.0.commit().await
    }

    async fn rollback(self) -> BTreeResult<()> {
        self.0.rollback().await
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::significant_drop_tightening,
        reason = "test transactions are consumed by commit"
    )]

    use std::{env, fs, path::PathBuf};

    use futures::executor::block_on;

    use super::*;

    #[test]
    fn byte_keys_use_lexicographic_ranges() {
        block_on(async {
            let path: PathBuf =
                env::temp_dir().join(format!("byte-tree-{}.db", uuid::Uuid::now_v7()));
            let db = Arc::new(Database::create(&path).expect("create database"));
            let tree = RedbByteBTree::new(db, "bytes");
            let mut tx = tree.transaction().await.expect("begin transaction");
            for key in [vec![0], vec![0, 1], vec![1]] {
                tx.insert(key.clone(), key).await.expect("insert key");
            }
            tx.commit().await.expect("commit");

            let entries = tree.range(vec![0]..vec![1]).collect::<Vec<_>>().await;
            let keys = entries
                .into_iter()
                .map(|entry| entry.expect("range").0)
                .collect::<Vec<_>>();
            assert_eq!(keys, vec![vec![0], vec![0, 1]]);
            drop(tree);
            fs::remove_file(path).expect("remove database");
        });
    }
}
