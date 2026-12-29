use std::{
    collections::{BTreeMap, BTreeSet},
    future::ready,
    ops::Bound,
    sync::{Arc, Mutex},
};

use async_stream::stream;
use btree::{BTreeRead, BTreeTransaction, CommitOrigin};
use btree_redb::{
    Bytes, RedbDatabase, RedbDatabaseReadTransaction, RedbDatabaseTransaction,
    internal::SharedNamespace,
};
use engine::{
    EngineError, EngineResult, Kernel, ReadTransaction, WriteTransaction, filter_sql_invalidations,
};

use futures::Stream;

#[derive(Clone, Debug)]
pub struct RedbKernel {
    database: RedbDatabase,
    namespace: Option<SharedNamespace>,
}

impl RedbKernel {
    #[must_use]
    pub fn change_revision(&self) -> u64 {
        self.database.change_revision()
    }

    #[must_use]
    pub fn local_client_revision(&self) -> u64 {
        self.database.local_client_revision()
    }

    #[must_use]
    pub fn new(database: Arc<redb::Database>) -> Self {
        Self {
            database: RedbDatabase::new(database),
            namespace: None,
        }
    }

    #[must_use]
    pub fn namespaced(namespace: SharedNamespace) -> Self {
        Self {
            database: namespace.database(),
            namespace: Some(namespace),
        }
    }

    #[must_use]
    pub const fn from_database(database: RedbDatabase) -> Self {
        Self {
            database,
            namespace: None,
        }
    }
}

fn table_name(namespace: Option<&SharedNamespace>, name: &str) -> String {
    namespace.map_or_else(
        || name.to_owned(),
        |namespace| namespace.table(&format!("sql:{name}")),
    )
}

fn check_decoded_row(budget: Option<&Mutex<(usize, usize)>>, row: &value::Row) -> EngineResult<()> {
    let Some(budget) = budget else {
        return Ok(());
    };
    let mut budget = budget.lock().expect("decoded read budget lock");
    let (entries, remaining) = &mut *budget;
    let mut bytes = size_of::<value::Row>();
    for value in &row.values {
        let size = match value {
            value::Value::Text(text) => text.len(),
            value::Value::Blob(blob) => blob.len(),
            value::Value::Json(_) | value::Value::Type(_) => {
                return Err(EngineError::Unsupported("bounded decoded value"));
            }
            _ => 0,
        };
        bytes = bytes
            .saturating_add(size_of::<value::Value>())
            .saturating_add(size);
    }
    if *entries == 0 || bytes > *remaining {
        return Err(EngineError::LimitExceeded);
    }
    *entries -= 1;
    *remaining -= bytes;
    drop(budget);
    Ok(())
}

#[derive(Debug)]
pub struct RedbKernelReadTransaction {
    database: RedbDatabaseReadTransaction,
    namespace: Option<SharedNamespace>,
    decoded_budget: Option<Mutex<(usize, usize)>>,
}

#[derive(Debug)]
pub struct RedbKernelTransaction {
    pub(crate) database: RedbDatabaseTransaction,
    namespace: Option<SharedNamespace>,
    decoded_budget: Option<Mutex<(usize, usize)>>,
    origin: CommitOrigin,
    derived_tables: BTreeSet<String>,
    key_invalidations: BTreeMap<(String, Vec<u8>), Option<Vec<u8>>>,
}

impl Kernel for RedbKernel {
    type ReadTransaction = RedbKernelReadTransaction;
    type WriteTransaction = RedbKernelTransaction;

    fn subscribe_changes(&self) -> Option<btree::ChangeSubscription> {
        Some(self.database.subscribe_changes())
    }

    fn subscribe_local_commits(&self) -> Option<btree::ChangeSubscription> {
        Some(self.database.subscribe_local_commits())
    }

    fn change_signal(&self) -> Option<btree::ChangeSignal> {
        Some(self.database.change_signal())
    }

    fn read_transaction(&self) -> impl Future<Output = EngineResult<Self::ReadTransaction>> + Send {
        ready(
            self.database
                .read_transaction()
                .map(|database| RedbKernelReadTransaction {
                    database,
                    namespace: self.namespace.clone(),
                    decoded_budget: None,
                })
                .map_err(EngineError::custom),
        )
    }

    async fn write_transaction(&self) -> EngineResult<Self::WriteTransaction> {
        self.database
            .transaction()
            .await
            .map(|database| RedbKernelTransaction {
                database,
                namespace: self.namespace.clone(),
                decoded_budget: None,
                origin: CommitOrigin::LocalClient,
                derived_tables: BTreeSet::new(),
                key_invalidations: BTreeMap::new(),
            })
            .map_err(EngineError::custom)
    }
}

impl RedbKernelReadTransaction {
    fn entries(&self, table: &str) -> btree_redb::RedbBTreeScopedReadTransaction<'_, Bytes, Bytes> {
        self.database
            .table(table_name(self.namespace.as_ref(), table))
    }
}

impl ReadTransaction for RedbKernelReadTransaction {
    fn set_read_limits(&mut self, entries: usize, bytes: usize) -> EngineResult<()> {
        self.database
            .set_read_limits(entries, bytes)
            .map_err(EngineError::custom)?;
        self.decoded_budget = Some(Mutex::new((entries, bytes)));
        Ok(())
    }

    fn check_read_row(&self, row: &value::Row) -> EngineResult<()> {
        check_decoded_row(self.decoded_budget.as_ref(), row)
    }

    fn read_limit_exceeded(&self) -> bool {
        self.database.read_limit_exceeded()
    }

    async fn get_bytes(&self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        self.entries(table)
            .get(&Bytes(key.to_vec()))
            .await
            .map(|value| value.map(|value| value.0))
            .map_err(EngineError::custom)
    }

    fn scan_bytes<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + Send + 'a {
        self.scan_bytes_range(table, (Bound::Unbounded, Bound::Unbounded))
    }

    fn scan_bytes_range<'a>(
        &'a self,
        table: &'a str,
        range: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + Send + 'a {
        stream! {
            let name = table.to_string();
            let entries = self.entries(&name);
            let map_bound = |bound| match bound {
                Bound::Included(key) => Bound::Included(Bytes(key)),
                Bound::Excluded(key) => Bound::Excluded(Bytes(key)),
                Bound::Unbounded => Bound::Unbounded,
            };
            let range = (map_bound(range.0), map_bound(range.1));
            for await entry in entries.range(range) {
                yield entry.map(|(key, value)| (key.0, value.0)).map_err(EngineError::custom);
            }
            drop(entries);
        }
    }
}

impl RedbKernelTransaction {
    fn table_name(&self, name: &str) -> String {
        table_name(self.namespace.as_ref(), name)
    }
    pub(crate) fn entries(
        &self,
        table: &str,
    ) -> btree_redb::RedbBTreeScopedTransaction<'_, Bytes, Bytes> {
        self.database.table(self.table_name(table))
    }
}

impl ReadTransaction for RedbKernelTransaction {
    fn set_read_limits(&mut self, entries: usize, bytes: usize) -> EngineResult<()> {
        self.database
            .set_read_limits(entries, bytes)
            .map_err(EngineError::custom)?;
        self.decoded_budget = Some(Mutex::new((entries, bytes)));
        Ok(())
    }

    fn check_read_row(&self, row: &value::Row) -> EngineResult<()> {
        check_decoded_row(self.decoded_budget.as_ref(), row)
    }

    fn read_limit_exceeded(&self) -> bool {
        self.database.read_limit_exceeded()
    }

    async fn get_bytes(&self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        self.entries(table)
            .get(&Bytes(key.to_vec()))
            .await
            .map(|value| value.map(|value| value.0))
            .map_err(EngineError::custom)
    }

    fn scan_bytes<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + Send + 'a {
        self.scan_bytes_range(table, (Bound::Unbounded, Bound::Unbounded))
    }

    fn scan_bytes_range<'a>(
        &'a self,
        table: &'a str,
        range: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + Send + 'a {
        stream! {
            let name = table.to_string();
            let entries = self.entries(&name);
            let map_bound = |bound| match bound {
                Bound::Included(key) => Bound::Included(Bytes(key)),
                Bound::Excluded(key) => Bound::Excluded(Bytes(key)),
                Bound::Unbounded => Bound::Unbounded,
            };
            let range = (map_bound(range.0), map_bound(range.1));
            for await entry in entries.range(range) {
                yield entry.map(|(key, value)| (key.0, value.0)).map_err(EngineError::custom);
            }
            drop(entries);
        }
    }
}

impl WriteTransaction for RedbKernelTransaction {
    fn ensure_table(&mut self, table: &str) -> impl Future<Output = EngineResult<()>> + Send {
        ready(
            self.database
                .create_table::<Bytes, Bytes>(&self.table_name(table))
                .map_err(EngineError::custom),
        )
    }

    fn drop_table(&mut self, table: &str) -> impl Future<Output = EngineResult<()>> + Send {
        ready(
            self.database
                .drop_table::<Bytes, Bytes>(&self.table_name(table))
                .map(|_| ())
                .map_err(EngineError::custom),
        )
    }

    async fn put_bytes(&mut self, table: &str, key: Vec<u8>, value: Vec<u8>) -> EngineResult<()> {
        self.entries(table)
            .insert(Bytes(key), Bytes(value))
            .await
            .map_err(EngineError::custom)
    }

    async fn remove_bytes(&mut self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        self.entries(table)
            .remove(&Bytes(key.to_vec()))
            .await
            .map(|value| value.map(|value| value.0))
            .map_err(EngineError::custom)
    }

    fn set_commit_origin(&mut self, origin: CommitOrigin) {
        self.origin = origin;
    }

    fn mark_derived_table(&mut self, table: &str) {
        self.derived_tables.insert(table.to_owned());
    }

    fn set_key_invalidation(
        &mut self,
        table: &str,
        physical_key: &[u8],
        logical_key: Option<Vec<u8>>,
    ) {
        self.key_invalidations
            .insert((table.to_owned(), physical_key.to_vec()), logical_key);
    }

    async fn commit(self) -> EngineResult<()> {
        self.commit_checked(|| ready(Ok::<(), EngineError>(())))
            .await
    }

    async fn commit_checked<Q, U, E>(self, check: Q) -> Result<(), E>
    where
        Q: FnOnce() -> U + Send,
        U: Future<Output = Result<(), E>> + Send,
        E: From<EngineError> + Send,
    {
        let Self {
            database,
            namespace,
            origin,
            derived_tables,
            key_invalidations,
            ..
        } = self;
        let namespace_prefix = namespace.as_ref().map(|ns| ns.table("sql:"));
        database
            .commit_checked_with_origin(
                origin,
                move |raw| {
                    filter_sql_invalidations(
                        origin,
                        raw,
                        &derived_tables,
                        &key_invalidations,
                        namespace_prefix.as_deref(),
                    )
                },
                check,
            )
            .await
            .map_err(EngineError::custom)?
    }

    fn rollback(self) -> impl Future<Output = EngineResult<()>> + Send {
        ready(self.database.rollback().map_err(EngineError::custom))
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::significant_drop_tightening,
        reason = "test transactions are consumed by commit or rollback"
    )]

    use std::{env, fs, path::PathBuf, sync::Arc};

    use futures::executor::block_on;
    use redb::backends::InMemoryBackend;
    use uuid::Uuid;

    use super::RedbKernel;
    use engine::{Kernel, ReadTransaction, WriteTransaction};

    #[test]
    fn read_transaction_runs_concurrently_with_writer_and_enforces_limits() {
        let database = Arc::new(
            redb::Database::builder()
                .create_with_backend(InMemoryBackend::new())
                .expect("in-memory Redb backend"),
        );
        let kernel = RedbKernel::new(Arc::clone(&database));
        block_on(async {
            let mut seed = kernel.write_transaction().await.expect("seed");
            seed.ensure_table("items").await.expect("ensure");
            seed.put_bytes("items", b"k1".to_vec(), b"v1".to_vec())
                .await
                .expect("put");
            seed.commit().await.expect("commit");

            let reader = kernel.read_transaction().await.expect("read snapshot");
            let mut writer = kernel.write_transaction().await.expect("writer");
            writer
                .put_bytes("items", b"k1".to_vec(), b"v2".to_vec())
                .await
                .expect("overwrite");
            writer.commit().await.expect("commit while reader open");

            assert_eq!(
                reader.get_bytes("items", b"k1").await.expect("old value"),
                Some(b"v1".to_vec())
            );
            let mut bounded = kernel.read_transaction().await.expect("bounded read");
            bounded.set_read_limits(1, 2).expect("set limits");
            bounded
                .get_bytes("items", b"k1")
                .await
                .expect_err("exceeds byte limit");
            assert!(bounded.read_limit_exceeded());
            bounded
                .check_read_row(&value::Row::new(vec![value::Value::Text(
                    "oversized".to_owned(),
                )]))
                .expect_err("decoded budget exhausted");
        });
    }

    #[test]
    fn missing_table_reads_do_not_create_physical_tables() {
        use std::ops::Bound;

        use futures::StreamExt;
        use redb::ReadableDatabase;

        let database = Arc::new(
            redb::Database::builder()
                .create_with_backend(InMemoryBackend::new())
                .expect("in-memory Redb backend"),
        );
        let kernel = RedbKernel::new(Arc::clone(&database));
        block_on(async {
            let mut changes = kernel.subscribe_changes().expect("subscription");
            let initial = changes.pending();
            assert!(changes.acknowledge(&initial));
            let reader = kernel.read_transaction().await.expect("read transaction");
            assert_eq!(
                reader
                    .get_bytes("missing", b"key")
                    .await
                    .expect("missing key"),
                None
            );
            assert!(
                reader
                    .scan_bytes("missing")
                    .collect::<Vec<_>>()
                    .await
                    .is_empty()
            );
            assert!(
                reader
                    .scan_bytes_range(
                        "missing",
                        (
                            Bound::Included(b"a".to_vec()),
                            Bound::Excluded(b"z".to_vec())
                        )
                    )
                    .collect::<Vec<_>>()
                    .await
                    .is_empty()
            );
            drop(reader);
            assert_eq!(changes.pending().invalidations(), []);
        });
        assert_eq!(
            database
                .begin_read()
                .expect("physical snapshot")
                .list_tables()
                .expect("physical tables")
                .count(),
            0
        );
    }

    #[test]
    fn logical_names_are_isolated_and_persisted() {
        let path = PathBuf::from(format!(
            "{}-engine-redb-names.redb",
            env::temp_dir().join(Uuid::now_v7().to_string()).display()
        ));
        let database = Arc::new(redb::Database::create(&path).expect("create redb database"));
        let kernel = RedbKernel::new(Arc::clone(&database));
        block_on(async {
            let mut transaction = kernel.write_transaction().await.expect("write transaction");
            transaction
                .ensure_table("alpha")
                .await
                .expect("ensure alpha");
            transaction.ensure_table("beta").await.expect("ensure beta");
            transaction
                .put_bytes("alpha", b"key".to_vec(), b"alpha".to_vec())
                .await
                .expect("put alpha");
            transaction
                .put_bytes("beta", b"key".to_vec(), b"beta".to_vec())
                .await
                .expect("put beta");
            transaction.commit().await.expect("commit");

            let transaction = kernel.read_transaction().await.expect("read transaction");
            assert_eq!(
                transaction
                    .get_bytes("alpha", b"key")
                    .await
                    .expect("get alpha"),
                Some(b"alpha".to_vec())
            );
            assert_eq!(
                transaction
                    .get_bytes("beta", b"key")
                    .await
                    .expect("get beta"),
                Some(b"beta".to_vec())
            );
        });
        drop(kernel);
        drop(database);
        fs::remove_file(path).expect("remove temp database");
    }
}
