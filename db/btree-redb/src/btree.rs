use std::{future::ready, marker::PhantomData, ops::RangeBounds, sync::Arc};

use async_lock::Mutex;
use async_stream::stream;
use futures::Stream;
use redb::{Database, ReadOnlyTable, ReadableDatabase, ReadableTableMetadata};

use crate::btree_crate::{
    BTree, BTreeError, BTreeRead, BTreeResult, ChangeSignal, ChangeSubscription,
};

use crate::{
    RedbBTreeTransaction,
    key::Key,
    redb::{RedbKey, RedbValue, table_definition},
    transaction::NativeWriteTransaction,
    value::Value,
};

#[derive(Clone, Debug)]
pub struct RedbBTree<K, V> {
    db: Arc<Database>,
    admission: Arc<Mutex<()>>,
    changes: ChangeSignal,
    invalidation_filter: Option<fn(&[u8]) -> bool>,
    shared: bool,
    name: String,
    _marker: PhantomData<(K, V)>,
}

impl<K, V> RedbBTree<K, V> {
    /// Subscribes to successfully committed storage changes.
    #[must_use]
    pub fn subscribe_changes(&self) -> ChangeSubscription {
        self.changes.subscribe()
    }

    /// Shares the commit signal for clones of this table handle.
    #[must_use]
    pub fn change_signal(&self) -> ChangeSignal {
        self.changes.clone()
    }

    /// Keeps only physical keys that represent changes relevant to this table's consumers.
    #[must_use]
    pub fn with_invalidation_filter(mut self, filter: fn(&[u8]) -> bool) -> Self {
        self.invalidation_filter = Some(filter);
        self
    }

    pub fn new(db: Arc<Database>, name: impl Into<String>) -> Self {
        Self {
            db,
            admission: Arc::new(Mutex::new(())),
            changes: ChangeSignal::default(),
            invalidation_filter: None,
            shared: false,
            name: name.into(),
            _marker: PhantomData,
        }
    }

    pub fn with_admission(
        db: Arc<Database>,
        name: impl Into<String>,
        admission: Arc<Mutex<()>>,
    ) -> Self {
        Self {
            db,
            admission,
            changes: ChangeSignal::default(),
            invalidation_filter: None,
            shared: true,
            name: name.into(),
            _marker: PhantomData,
        }
    }
}

impl<K: RedbKey, V: RedbValue> RedbBTree<K, V> {
    fn snapshot(&self) -> BTreeResult<RedbSnapshot<K, V>> {
        let db = self.db.begin_read().map_err(BTreeError::custom)?;
        match db.open_table(table_definition::<K, V>(&self.name)) {
            Ok(table) => Ok(RedbSnapshot(Some(table))),
            Err(redb::TableError::TableDoesNotExist(_)) if self.shared => Ok(RedbSnapshot(None)),
            Err(error) => Err(BTreeError::custom(error)),
        }
    }
}

impl<K: RedbKey, V: RedbValue> BTreeRead<K, V> for RedbBTree<K, V> {
    async fn get(&self, key: &K) -> BTreeResult<Option<V>> {
        self.snapshot()?.get(key).await
    }

    fn range<R>(&self, range: R) -> impl Stream<Item = BTreeResult<(K, V)>> + Send
    where
        R: RangeBounds<K> + Clone + Send,
    {
        stream! {
            let snapshot = self.snapshot()?;
            let entries = snapshot.range(range);
            futures::pin_mut!(entries);
            while let Some(entry) = futures::StreamExt::next(&mut entries).await {
                yield entry;
            }
        }
    }

    async fn is_empty(&self) -> BTreeResult<bool> {
        self.snapshot()?.is_empty().await
    }
}

struct RedbSnapshot<K: RedbKey, V: RedbValue>(Option<ReadOnlyTable<Key<K>, Value<V>>>);

impl<K: RedbKey, V: RedbValue> BTreeRead<K, V> for RedbSnapshot<K, V> {
    fn get(&self, key: &K) -> impl Future<Output = BTreeResult<Option<V>>> {
        ready((|| {
            let Some(table) = &self.0 else {
                return Ok(None);
            };
            let guard = table
                .get(Key::new(key.clone()))
                .map_err(BTreeError::custom)?;
            Ok(guard.map(|guard| guard.value().into_inner()))
        })())
    }

    fn range<R>(&self, range: R) -> impl Stream<Item = BTreeResult<(K, V)>> + Send
    where
        R: RangeBounds<K> + Send,
    {
        stream! {
            let Some(table) = &self.0 else {
                return;
            };
            let results = table.range(Key::range(range)).map_err(BTreeError::custom)?;
            for result in results {
                let (key, value) = result.map_err(BTreeError::custom)?;
                yield Ok((key.value().into_inner(), value.value().into_inner()));
            }
        }
    }

    fn is_empty(&self) -> impl Future<Output = BTreeResult<bool>> {
        ready(self.0.as_ref().map_or(Ok(true), |table| {
            table.is_empty().map_err(BTreeError::custom)
        }))
    }
}

impl<K, V> BTree<K, V> for RedbBTree<K, V>
where
    K: RedbKey,
    V: RedbValue,
{
    type Transaction = RedbBTreeTransaction<K, V>;

    fn read_snapshot(&self) -> impl Future<Output = BTreeResult<impl BTreeRead<K, V>>> {
        ready(self.snapshot())
    }

    async fn transaction(&self) -> BTreeResult<Self::Transaction> {
        if self.shared {
            let transaction = NativeWriteTransaction::new_shared(
                Arc::clone(&self.db),
                Arc::clone(&self.admission),
                self.changes.clone(),
            )?;
            return Ok(RedbBTreeTransaction::new(
                transaction.with_invalidation_filter(self.invalidation_filter),
                &self.name,
            ));
        }
        let admission = self.admission.lock_arc().await;
        let tx = self.db.begin_write().map_err(BTreeError::custom)?;
        let snapshot = self.db.begin_read().map_err(BTreeError::custom)?;

        let tx = NativeWriteTransaction::new(tx, snapshot, admission, self.changes.clone());
        Ok(RedbBTreeTransaction::new(
            tx.with_invalidation_filter(self.invalidation_filter),
            &self.name,
        ))
    }
}

#[cfg(test)]
mod test {
    #![allow(
        clippy::significant_drop_tightening,
        reason = "test transactions are consumed by commit or rollback"
    )]

    use std::{env, fs, path::PathBuf};

    use futures::{StreamExt, executor::block_on};

    use super::*;
    use crate::RedbDatabase;
    use crate::btree_crate::BTreeTransaction;

    fn tmp_path() -> PathBuf {
        let mut path = env::temp_dir();
        let name = format!("test-{}", uuid::Uuid::now_v7());
        path.push(format!("db-redb-{name}.db"));
        path
    }

    fn create_tree<K, V>(table_name: &str) -> RedbBTree<K, V>
    where
        K: RedbKey,
        V: RedbValue,
    {
        let db = Database::create(tmp_path()).expect("failed to create database");
        let tx = db.begin_write().expect("failed to begin transaction");
        tx.open_table(table_definition::<K, V>(table_name))
            .expect("failed to create table");
        tx.commit().expect("failed to commit transaction");
        RedbBTree::<K, V>::new(Arc::new(db), table_name)
    }

    #[test]
    fn it_works() {
        block_on(async {
            let tree = create_tree::<String, String>("test_tree");

            let mut tx = tree
                .transaction()
                .await
                .expect("failed to create transaction");
            tx.insert("key1".to_string(), "value1".to_string())
                .await
                .expect("failed to insert");
            tx.commit().await.expect("failed to commit");

            let got = tree
                .get(&"key1".to_string())
                .await
                .expect("failed to get")
                .expect("missing key");

            assert_eq!(got, "value1".to_string());
        });
    }

    #[test]
    fn insert_and_get() {
        block_on(async {
            let tree = create_tree("ctx_tree");

            let mut tx = tree
                .transaction()
                .await
                .expect("failed to create transaction");
            tx.insert("foo".to_string(), "bar".to_string())
                .await
                .expect("insert failed");
            tx.commit().await.expect("commit failed");

            let value = tree
                .get(&"foo".to_string())
                .await
                .expect("get failed")
                .expect("key missing");
            assert_eq!(value, "bar".to_string());
        });
    }

    #[test]
    fn insert_multiple_keys() {
        block_on(async {
            let tree = create_tree("ctx_nums");

            let mut tx = tree.transaction().await.expect("fail transaction");
            tx.insert(1u64, "1".to_string())
                .await
                .expect("insert 1 failed");
            tx.insert(2u64, "2".to_string())
                .await
                .expect("insert 2 failed");
            tx.insert(3u64, "3".to_string())
                .await
                .expect("insert 3 failed");
            tx.commit().await.expect("commit failed");

            for key in [1u64, 2u64, 3u64] {
                let value = tree
                    .get(&key)
                    .await
                    .expect("get failed")
                    .expect("key missing");
                assert_eq!(value, format!("{key}"), "wrong value for key {}", key);
            }
        });
    }

    #[test]
    fn get_nonexistent_key() {
        block_on(async {
            let tree = create_tree::<String, String>("ctx_empty");

            let result = tree
                .get(&"nonexistent".to_string())
                .await
                .expect("get failed");
            assert!(result.is_none(), "should return none for missing key");
        });
    }

    #[test]
    fn range_query() {
        block_on(async {
            let tree = create_tree("ctx_range");

            // Insert keys 1-5
            let mut tx = tree.transaction().await.expect("fail transaction");
            for i in 1..=5 {
                tx.insert(i, format!("value_{i}").to_string())
                    .await
                    .expect("insert failed");
            }
            tx.commit().await.expect("commit failed");

            let mut count = 0;
            let results = tree.range(2u64..=4u64).collect::<Vec<_>>().await;
            for result in results {
                let (k, v) = result.expect("range error");
                assert_eq!(k, count + 2); // Should be in order: 2, 3, 4
                assert_eq!(v, format!("value_{k}"));
                count += 1;
            }
            assert_eq!(count, 3, "should have retrieved 3 items");
        });
    }

    #[test]
    fn insert_overwrite() {
        block_on(async {
            let tree = create_tree::<String, String>("ctx_override");

            // Insert same key multiple times (should overwrite)
            let mut tx = tree.transaction().await.expect("fail transaction");
            tx.insert("key".to_string(), "first".to_string())
                .await
                .expect("insert 1 failed");
            tx.insert("key".to_string(), "second".to_string())
                .await
                .expect("insert 2 failed");
            tx.insert("key".to_string(), "third".to_string())
                .await
                .expect("insert 3 failed");
            tx.commit().await.expect("commit failed");

            // Should only have the last value
            let value = tree
                .get(&"key".to_string())
                .await
                .expect("get failed")
                .expect("key missing");
            assert_eq!(value, "third", "should overwrite previous values");
        });
    }

    #[test]
    fn database_transaction_commits_multiple_tables_once() {
        block_on(async {
            let db = Arc::new(Database::create(tmp_path()).expect("failed to create database"));
            let database = RedbDatabase::new(Arc::clone(&db));

            let transaction = database
                .transaction()
                .await
                .expect("failed to begin transaction");
            let mut first = transaction.table::<String, String>("first");
            first
                .insert("key".into(), "first".into())
                .await
                .expect("failed to insert first value");
            first.commit().await.expect("scoped commit failed");
            let mut second = transaction.table::<String, String>("second");
            second
                .insert("key".into(), "second".into())
                .await
                .expect("failed to insert second value");
            second.commit().await.expect("scoped commit failed");
            transaction
                .commit()
                .await
                .expect("failed to commit database transaction");

            let first = RedbBTree::<String, String>::new(Arc::clone(&db), "first");
            let second = RedbBTree::<String, String>::new(db, "second");
            assert_eq!(
                first.get(&"key".into()).await.expect("get failed"),
                Some("first".into())
            );
            assert_eq!(
                second.get(&"key".into()).await.expect("get failed"),
                Some("second".into())
            );
        });
    }

    #[test]
    fn range_empty() {
        block_on(async {
            let tree = create_tree::<String, String>("ctx_empty_range");

            let results = tree.range(..).collect::<Vec<_>>().await;

            assert!(results.is_empty());
        });
    }

    #[test]
    fn vec_keys_and_values_are_ordered_and_ranged() {
        block_on(async {
            let tree = create_tree::<String, Vec<u8>>("ctx_vec_bytes");
            let mut tx = tree.transaction().await.expect("transaction failed");
            for (key, value) in [
                ("a", vec![0]),
                ("b", vec![0, 1]),
                ("c", vec![1]),
                ("d", vec![2]),
            ] {
                tx.insert(key.to_string(), value)
                    .await
                    .expect("insert failed");
            }
            tx.commit().await.expect("commit failed");

            let results = tree
                .range("b".to_string()..="c".to_string())
                .collect::<Vec<_>>()
                .await;
            let results = results
                .into_iter()
                .map(|result| result.expect("range failed"))
                .collect::<Vec<_>>();
            assert_eq!(
                results,
                vec![("b".to_string(), vec![0, 1]), ("c".to_string(), vec![1])]
            );
        });
    }

    #[test]
    fn transaction_reads_its_writes_and_rollback_discards_them() {
        block_on(async {
            let tree = create_tree::<String, Vec<u8>>("ctx_read_your_writes");
            let mut tx = tree.transaction().await.expect("transaction failed");
            let key = "key".to_string();
            let value = vec![3, 4];
            tx.insert(key.clone(), value.clone())
                .await
                .expect("insert failed");

            assert_eq!(
                tx.get(&key).await.expect("transaction get failed"),
                Some(value)
            );
            tx.rollback().await.expect("rollback failed");
            assert_eq!(tree.get(&key).await.expect("tree get failed"), None);
        });
    }

    #[test]
    fn named_table_survives_database_reopen() {
        block_on(async {
            let path = tmp_path();
            let db = Arc::new(Database::create(&path).expect("database create failed"));
            let tree = RedbBTree::<String, Vec<u8>>::new(Arc::clone(&db), "persistent_bytes");
            let mut tx = tree.transaction().await.expect("transaction failed");
            tx.insert("key".to_string(), vec![9, 10])
                .await
                .expect("insert failed");
            tx.commit().await.expect("commit failed");

            drop(tree);
            drop(db);

            let db = Arc::new(Database::open(&path).expect("database reopen failed"));
            let tree = RedbBTree::<String, Vec<u8>>::new(db, "persistent_bytes");
            assert_eq!(
                tree.get(&"key".to_string()).await.expect("get failed"),
                Some(vec![9, 10])
            );
            drop(tree);
            fs::remove_file(path).expect("failed to remove database file");
        });
    }

    #[test]
    fn shared_read_treats_unwritten_table_as_empty() {
        block_on(async {
            let path = tmp_path();
            let db = Arc::new(Database::create(&path).expect("database create failed"));
            let shared = RedbBTree::<String, Vec<u8>>::with_admission(
                Arc::clone(&db),
                "unwritten_shared",
                Arc::new(Mutex::new(())),
            );
            assert_eq!(
                shared
                    .get(&"missing".to_string())
                    .await
                    .expect("shared get"),
                None
            );
            assert!(shared.is_empty().await.expect("shared is_empty"));
            let items: Vec<_> = shared.range(..).collect().await;
            assert!(items.is_empty());

            let standalone = RedbBTree::<String, Vec<u8>>::new(db, "unwritten_standalone");
            standalone
                .get(&"missing".to_string())
                .await
                .expect_err("an unwritten standalone table is missing");
            drop(standalone);
            drop(shared);
            fs::remove_file(path).expect("failed to remove database file");
        });
    }
}
