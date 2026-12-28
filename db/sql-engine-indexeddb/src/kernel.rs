use std::ops::Bound;

use btree::{BTreeError, ChangeSubscription};
use btree_indexeddb::{Database, WriteTransaction};
use engine::{EngineError, EngineResult, Kernel, KernelTransaction};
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
}

#[derive(Debug)]
pub struct IndexedDbTransaction {
    staged: WriteTransaction,
}

impl Kernel for IndexedDbKernel {
    type Transaction = IndexedDbTransaction;

    fn subscribe_changes(&self) -> Option<ChangeSubscription> {
        Some(self.database.subscribe_changes())
    }

    async fn transaction(&self) -> EngineResult<Self::Transaction> {
        WriteTransaction::begin(self.database.clone())
            .await
            .map(|staged| IndexedDbTransaction { staged })
            .map_err(storage_error)
    }
}

impl KernelTransaction for IndexedDbTransaction {
    async fn ensure_table(&mut self, table: &str) -> EngineResult<()> {
        self.staged.ensure_table(table).await.map_err(storage_error)
    }

    async fn drop_table(&mut self, table: &str) -> EngineResult<()> {
        self.staged.drop_table(table).await.map_err(storage_error)
    }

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

    async fn put_bytes(&mut self, table: &str, key: Vec<u8>, value: Vec<u8>) -> EngineResult<()> {
        self.staged
            .put(table, key, value)
            .await
            .map_err(storage_error)
    }

    async fn remove_bytes(&mut self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        self.staged.remove(table, key).await.map_err(storage_error)
    }

    async fn commit(self) -> EngineResult<()> {
        self.staged.commit().await.map_err(storage_error)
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
