use core::future::ready;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Bound,
};

use btree::{BTreeError, ChangeSignal, ChangeSubscription, CommitOrigin};
use btree_indexeddb::{
    Database, ReadTransaction as RawReadTransaction, WriteTransaction as RawWrite,
};
use engine::{
    EngineError, EngineResult, Kernel, ReadTransaction, WriteTransaction, filter_sql_invalidations,
    is_local_metadata_storage,
};
use futures::{Stream, StreamExt};

#[derive(Clone, Debug)]
pub struct IndexedDbKernel {
    database: Database,
}

impl IndexedDbKernel {
    pub async fn open(name: &str) -> EngineResult<Self> {
        Database::open(name, "sql")
            .await
            .map(|database| Self { database })
            .map_err(EngineError::custom)
    }

    /// Calls `inspect` under the IndexedDB commit revision read fence.
    /// # Errors
    /// Returns an error if the revision read fails.
    pub async fn inspect_revision<T: 'static>(
        &self,
        inspect: impl FnOnce(u64) -> T + 'static,
    ) -> EngineResult<T> {
        self.database
            .inspect_revision(inspect)
            .await
            .map_err(EngineError::custom)
    }

    /// Calls `inspect` under the IndexedDB logical commit revision read fence.
    /// # Errors
    /// Returns an error if the logical revision read fails.
    pub async fn inspect_logical_revision<T: 'static>(
        &self,
        local_only: bool,
        inspect: impl FnOnce(u64) -> T + 'static,
    ) -> EngineResult<T> {
        self.database
            .inspect_logical_revision(local_only, inspect)
            .await
            .map_err(EngineError::custom)
    }
}

#[derive(Debug)]
pub struct IndexedDbReadTransaction {
    snapshot: RawReadTransaction,
}

#[derive(Debug)]
pub struct IndexedDbTransaction {
    staged: RawWrite,
    origin: CommitOrigin,
    derived_tables: BTreeSet<String>,
    key_invalidations: BTreeMap<(String, Vec<u8>), Option<Vec<u8>>>,
}

impl Kernel for IndexedDbKernel {
    type ReadTransaction = IndexedDbReadTransaction;
    type WriteTransaction = IndexedDbTransaction;

    fn subscribe_changes(&self) -> Option<ChangeSubscription> {
        Some(self.database.subscribe_changes())
    }

    fn subscribe_local_commits(&self) -> Option<ChangeSubscription> {
        Some(self.database.subscribe_local_commits())
    }

    fn change_signal(&self) -> Option<ChangeSignal> {
        Some(self.database.change_signal())
    }

    fn read_transaction(&self) -> impl Future<Output = EngineResult<Self::ReadTransaction>> {
        ready(Ok(IndexedDbReadTransaction {
            snapshot: self.database.read_transaction(),
        }))
    }

    async fn write_transaction(&self) -> EngineResult<Self::WriteTransaction> {
        RawWrite::begin(self.database.clone())
            .await
            .map(|staged| IndexedDbTransaction {
                staged,
                origin: CommitOrigin::LocalClient,
                derived_tables: BTreeSet::new(),
                key_invalidations: BTreeMap::new(),
            })
            .map_err(storage_error)
    }
}

impl ReadTransaction for IndexedDbReadTransaction {
    async fn get_bytes(&self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        self.snapshot.get(table, key).await.map_err(storage_error)
    }

    fn scan_bytes<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + 'a {
        self.scan_bytes_range(table, (Bound::Unbounded, Bound::Unbounded))
    }

    fn scan_bytes_range<'a>(
        &'a self,
        table: &'a str,
        range: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + 'a {
        self.snapshot
            .range(table, range)
            .map(|row| row.map_err(storage_error))
    }
}

impl ReadTransaction for IndexedDbTransaction {
    async fn get_bytes(&self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        self.staged.get(table, key).await.map_err(storage_error)
    }

    fn scan_bytes<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + 'a {
        self.scan_bytes_range(table, (Bound::Unbounded, Bound::Unbounded))
    }

    fn scan_bytes_range<'a>(
        &'a self,
        table: &'a str,
        range: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + 'a {
        self.staged
            .range(table, range)
            .map(|row| row.map_err(storage_error))
    }
}

impl WriteTransaction for IndexedDbTransaction {
    fn ensure_table(&mut self, table: &str) -> impl Future<Output = EngineResult<()>> {
        self.staged.ensure_table(table);
        ready(Ok(()))
    }

    async fn drop_table(&mut self, table: &str) -> EngineResult<()> {
        self.staged.drop_table(table).await.map_err(storage_error)
    }

    async fn put_bytes(&mut self, table: &str, key: Vec<u8>, value: Vec<u8>) -> EngineResult<()> {
        self.staged
            .put(table, key, value)
            .await
            .map_err(storage_error)
    }

    async fn remove_bytes(&mut self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        self.staged.remove(table, key).await.map_err(storage_error)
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
        let Self {
            staged,
            origin,
            derived_tables,
            key_invalidations,
        } = self;
        let derived_for_map = derived_tables.clone();
        let keys_for_map = key_invalidations.clone();
        staged
            .commit_with_origin(
                origin,
                |table| !is_local_metadata_storage(table) && !derived_tables.contains(table),
                |table, key| {
                    !is_local_metadata_storage(table)
                        && !derived_tables.contains(table)
                        && !matches!(
                            key_invalidations.get(&(table.to_owned(), key.to_vec())),
                            Some(None)
                        )
                },
                move |raw| {
                    filter_sql_invalidations(origin, raw, &derived_for_map, &keys_for_map, None)
                },
            )
            .await
            .map_err(storage_error)
    }

    async fn commit_checked<Q, U, E>(self, check: Q) -> Result<(), E>
    where
        Q: FnOnce() -> U,
        U: Future<Output = Result<(), E>>,
        E: From<EngineError>,
    {
        // No yield between admission and issuing the revision-checked IndexedDB transaction.
        check().await?;
        self.commit().await.map_err(E::from)
    }

    async fn rollback(self) -> EngineResult<()> {
        Ok(())
    }
}

fn storage_error(error: BTreeError) -> EngineError {
    match error {
        BTreeError::Conflict => EngineError::TransactionConflict,
        other => EngineError::custom(other),
    }
}
