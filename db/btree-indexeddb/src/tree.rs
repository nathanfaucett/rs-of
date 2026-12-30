use std::{
    collections::BTreeMap,
    ops::{Bound, RangeBounds},
};

use btree::{BTree, BTreeRead, BTreeResult, BTreeTransaction, StorageInvalidation};
use futures::{Stream, TryStreamExt, stream};
use js_sys::{Array, Uint8Array};
use wasm_bindgen::JsValue;

use crate::Database;

#[derive(Clone, Debug)]
pub struct ByteBTree {
    database: Database,
    table: String,
    invalidation_filter: Option<fn(&[u8]) -> bool>,
}

impl ByteBTree {
    /// A table handle; table creation is staged with its first mutation.
    pub fn new(database: Database, table: impl Into<String>) -> Self {
        Self {
            database,
            table: table.into(),
            invalidation_filter: None,
        }
    }

    /// Keeps only physical keys that represent changes relevant to this table's consumers.
    #[must_use]
    pub fn with_invalidation_filter(mut self, filter: fn(&[u8]) -> bool) -> Self {
        self.invalidation_filter = Some(filter);
        self
    }

    /// Returns this table's physical database.
    pub const fn database(&self) -> &Database {
        &self.database
    }

    pub(crate) fn pages<R>(
        &self,
        range: R,
        revision: Option<u64>,
    ) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>> + use<R>
    where
        R: RangeBounds<Vec<u8>> + Clone,
    {
        let tree = self.clone();
        stream::try_unfold(Some((range, None, revision)), move |state| {
            let tree = tree.clone();
            async move {
                let Some((range, last, revision)) = state else {
                    return Ok(None);
                };
                let lower = last
                    .as_ref()
                    .map_or_else(|| range.start_bound(), Bound::Excluded);
                let upper = range.end_bound();
                if let (
                    Bound::Included(start) | Bound::Excluded(start),
                    Bound::Included(end) | Bound::Excluded(end),
                ) = (lower, upper)
                    && (start > end
                        || (start == end
                            && !matches!((lower, upper), (Bound::Included(_), Bound::Included(_)))))
                {
                    return Ok(None);
                }
                let (revision, page, more) = tree
                    .database
                    .range_page(&tree.table, lower, upper, revision)
                    .await?;
                if page.is_empty() {
                    return Ok(None);
                }
                let next = if more {
                    let (last, _) = page.last_key_value().expect("nonempty range page");
                    Some((range, Some(last.clone()), Some(revision)))
                } else {
                    None
                };
                Ok(Some((stream::iter(page.into_iter().map(Ok)), next)))
            }
        })
        .try_flatten()
    }

    pub(crate) async fn read(
        &self,
        key: &Vec<u8>,
        revision: Option<u64>,
    ) -> BTreeResult<Option<Vec<u8>>> {
        let (_, page, _) = self
            .database
            .range_page(
                &self.table,
                Bound::Included(key),
                Bound::Included(key),
                revision,
            )
            .await?;
        Ok(page.into_values().next())
    }
}

impl BTreeRead<Vec<u8>, Vec<u8>> for ByteBTree {
    async fn get(&self, key: &Vec<u8>) -> BTreeResult<Option<Vec<u8>>> {
        self.read(key, None).await
    }

    fn range<R>(&self, range: R) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>>
    where
        R: RangeBounds<Vec<u8>> + Clone,
    {
        self.pages(range, None)
    }
}

impl BTree<Vec<u8>, Vec<u8>> for ByteBTree {
    type Transaction = Transaction;

    async fn read_snapshot(&self) -> BTreeResult<impl BTreeRead<Vec<u8>, Vec<u8>>> {
        let revision = self
            .database
            .inspect_revision(core::convert::identity)
            .await?;
        Ok(ReadSnapshot {
            tree: self.clone(),
            revision,
        })
    }

    async fn transaction(&self) -> BTreeResult<Transaction> {
        let revision = self
            .database
            .inspect_revision(core::convert::identity)
            .await?;
        Ok(Transaction::at_revision(self.clone(), revision))
    }
}

struct ReadSnapshot {
    tree: ByteBTree,
    revision: u64,
}

impl BTreeRead<Vec<u8>, Vec<u8>> for ReadSnapshot {
    async fn get(&self, key: &Vec<u8>) -> BTreeResult<Option<Vec<u8>>> {
        self.tree.read(key, Some(self.revision)).await
    }

    fn range<R>(&self, range: R) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>>
    where
        R: RangeBounds<Vec<u8>> + Clone,
    {
        self.tree.pages(range, Some(self.revision))
    }
}

#[derive(Debug)]
struct RecordChange {
    original: Option<Vec<u8>>,
    value: Option<Vec<u8>>,
}

#[derive(Debug)]
pub struct Transaction {
    tree: ByteBTree,
    revision: u64,
    changes: BTreeMap<Vec<u8>, RecordChange>,
}

impl Transaction {
    pub(crate) fn at_revision(tree: ByteBTree, revision: u64) -> Self {
        Self {
            tree,
            revision,
            changes: BTreeMap::new(),
        }
    }

    pub(crate) fn append_changes(
        self,
        records: &Array,
        invalidations: &mut Vec<StorageInvalidation>,
    ) {
        for (key, change) in self.changes {
            if change.value == change.original {
                continue;
            }
            let record = Array::new();
            record.push(&self.tree.table.as_str().into());
            record.push(&Uint8Array::from(key.as_slice()));
            record.push(&change.value.map_or(JsValue::NULL, |bytes| {
                Uint8Array::from(bytes.as_slice()).into()
            }));
            records.push(&record);
            if self.tree.invalidation_filter.is_none_or(|keep| keep(&key)) {
                invalidations.push(StorageInvalidation::Key {
                    table: self.tree.table.clone(),
                    key,
                });
            }
        }
    }

    async fn stage(&mut self, key: Vec<u8>, value: Option<Vec<u8>>) -> BTreeResult<()> {
        if let Some(change) = self.changes.get_mut(&key) {
            change.value = value;
        } else {
            let original = self.tree.read(&key, Some(self.revision)).await?;
            self.changes.insert(key, RecordChange { original, value });
        }
        Ok(())
    }
}

impl BTreeRead<Vec<u8>, Vec<u8>> for Transaction {
    async fn get(&self, key: &Vec<u8>) -> BTreeResult<Option<Vec<u8>>> {
        match self.changes.get(key) {
            Some(change) => Ok(change.value.clone()),
            None => self.tree.read(key, Some(self.revision)).await,
        }
    }

    fn range<R>(&self, range: R) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>>
    where
        R: RangeBounds<Vec<u8>> + Clone,
    {
        let stored = Box::pin(self.tree.pages(range.clone(), Some(self.revision)));
        let staged = self
            .changes
            .iter()
            .filter(move |(key, _)| range.contains(key))
            .peekable();
        stream::try_unfold(
            (stored, None, staged),
            async |(mut stored, mut row, mut staged)| {
                loop {
                    if row.is_none() {
                        row = stored.try_next().await?;
                    }
                    if let Some((key, _)) = staged.peek()
                        && row
                            .as_ref()
                            .is_none_or(|(stored_key, _)| *key <= stored_key)
                    {
                        let (key, change) = staged.next().expect("peeked staged record");
                        if row
                            .as_ref()
                            .is_some_and(|(stored_key, _)| key == stored_key)
                        {
                            row = None;
                        }
                        if let Some(value) = &change.value {
                            return Ok(Some(((key.clone(), value.clone()), (stored, row, staged))));
                        }
                        continue;
                    }
                    return Ok(row
                        .take()
                        .map(|row_value| (row_value, (stored, row, staged))));
                }
            },
        )
    }
}

impl BTreeTransaction<Vec<u8>, Vec<u8>> for Transaction {
    async fn insert(&mut self, key: Vec<u8>, value: Vec<u8>) -> BTreeResult<()> {
        self.stage(key, Some(value)).await
    }

    async fn update<F>(&mut self, key: Vec<u8>, update: F) -> BTreeResult<Option<()>>
    where
        F: FnOnce(&mut Vec<u8>) -> BTreeResult<()>,
    {
        let Some(mut value) = self.get(&key).await? else {
            return Ok(None);
        };
        update(&mut value)?;
        self.stage(key, Some(value)).await?;
        Ok(Some(()))
    }

    async fn remove(&mut self, key: &Vec<u8>) -> BTreeResult<Option<Vec<u8>>> {
        let previous = self.get(key).await?;
        if previous.is_some() {
            self.stage(key.clone(), None).await?;
        }
        Ok(previous)
    }

    fn remove_range<R>(&mut self, range: R) -> impl Stream<Item = BTreeResult<(Vec<u8>, Vec<u8>)>>
    where
        R: RangeBounds<Vec<u8>> + Clone,
    {
        stream::once(async move {
            let removed: Vec<_> = self.range(range).try_collect().await?;
            for (key, value) in &removed {
                if let Some(change) = self.changes.get_mut(key) {
                    change.value = None;
                } else {
                    self.changes.insert(
                        key.clone(),
                        RecordChange {
                            original: Some(value.clone()),
                            value: None,
                        },
                    );
                }
            }
            Ok(stream::iter(removed.into_iter().map(Ok)))
        })
        .try_flatten()
    }

    async fn commit(self) -> BTreeResult<()> {
        let tree = self.tree.clone();
        let revision = self.revision;
        tree.database.check_open()?;
        let records = Array::new();
        let mut invalidations = Vec::new();
        self.append_changes(&records, &mut invalidations);
        if records.length() == 0 {
            return Ok(());
        }
        let tables = Array::new();
        let table = Array::new();
        table.push(&tree.table.as_str().into());
        table.push(&JsValue::TRUE);
        tables.push(&table);
        tree.database
            .apply(revision, tables, records, invalidations)
            .await
    }

    async fn rollback(self) -> BTreeResult<()> {
        Ok(())
    }
}
