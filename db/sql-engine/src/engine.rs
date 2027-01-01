use core::sync::atomic::{AtomicUsize, Ordering};

#[cfg(not(feature = "std"))]
use alloc::boxed::Box;
#[cfg(not(feature = "std"))]
use alloc::{
    string::{String, ToString},
    sync::Arc,
    vec,
    vec::Vec,
};
use btree::BTreeError;
use schema::{IndexSchema, TableSchema};
use value::{FromRow, Row, Value};

#[cfg(feature = "std")]
use std::sync::Arc;

use platform::{MaybeSend, MaybeSync};

use thiserror::Error;

use query::{QueryParams, QueryResult, Statement, TranslateError, Translator};

#[cfg(feature = "std")]
use crate::{DocumentChangeId, Uuid, document::RowReconciler};
use crate::{
    codec::RowCodec,
    executor::{
        execute_in_transaction, execute_statement, resolve_row as resolve_conflicted_row,
        row_conflict_values as conflicted_row_values, row_conflicts as conflicted_row_columns,
        row_conflicts_batch as conflicted_rows_columns, table_schema,
    },
    index::lookup as index_lookup,
    kernel::{Kernel, ReadTransaction, WriteTransaction},
    schema::{index_schema, observe_schema},
    sql_transaction::SqlTransaction,
};
#[cfg(feature = "std")]
use crate::{index::update_row, schema::active_user_row};

pub const MAX_ROW_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_ROW_HISTORY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RowWriteLimits {
    pub max_row_payload_bytes: usize,
    pub max_row_history_bytes: usize,
}

impl Default for RowWriteLimits {
    fn default() -> Self {
        Self {
            max_row_payload_bytes: MAX_ROW_PAYLOAD_BYTES,
            max_row_history_bytes: MAX_ROW_HISTORY_BYTES,
        }
    }
}

#[derive(Error, Debug)]
pub enum EngineError {
    #[error("Translate error: {0}")]
    TranslateError(#[from] TranslateError),

    #[error("Unsupported query shape for MVP executor: {0}")]
    Unsupported(&'static str),

    #[error("Invalid query: {0}")]
    InvalidQuery(&'static str),

    #[error("Limit exceeded")]
    LimitExceeded,

    #[error("Sync dependency is unavailable")]
    SyncDependencyUnavailable,

    #[error("Error: Conflict")]
    TransactionConflict,

    #[error("Error: {0}")]
    Custom(String),
}

impl EngineError {
    #[allow(
        clippy::needless_pass_by_value,
        reason = "accepts owned errors directly and through Result::map_err"
    )]
    pub fn custom<T>(error: T) -> Self
    where
        T: ToString,
    {
        Self::Custom(error.to_string())
    }
}

impl From<BTreeError> for EngineError {
    fn from(error: BTreeError) -> Self {
        match error {
            BTreeError::Conflict => Self::TransactionConflict,
            error => Self::custom(error),
        }
    }
}

impl From<EngineError> for BTreeError {
    fn from(error: EngineError) -> Self {
        match error {
            EngineError::TransactionConflict => Self::Conflict,
            error => Self::custom(error),
        }
    }
}

pub type EngineResult<T> = Result<T, EngineError>;

pub type TimestampProvider = fn() -> uuid::Timestamp;

pub type SchemaObservation = (
    Vec<TableSchema>,
    Vec<IndexSchema>,
    Vec<(&'static str, uuid::Uuid, Row)>,
);

#[cfg(feature = "std")]
fn default_timestamp_provider() -> uuid::Timestamp {
    uuid::Timestamp::now(uuid::NoContext)
}

#[allow(
    missing_debug_implementations,
    reason = "kernel and reconciler contracts do not require Debug"
)]
pub struct Engine<K, R> {
    pub(crate) kernel: Arc<K>,
    pub(crate) reconciler: Arc<R>,
    pub(crate) timestamp_provider: TimestampProvider,
    pub(crate) row_write_limits: Arc<(AtomicUsize, AtomicUsize)>,
}

impl<K, R> Clone for Engine<K, R> {
    fn clone(&self) -> Self {
        Self {
            kernel: Arc::clone(&self.kernel),
            reconciler: Arc::clone(&self.reconciler),
            timestamp_provider: self.timestamp_provider,
            row_write_limits: Arc::clone(&self.row_write_limits),
        }
    }
}

#[cfg(feature = "std")]
impl<K, R> From<(K, R)> for Engine<K, R> {
    fn from((kernel, reconciler): (K, R)) -> Self {
        Self {
            kernel: Arc::new(kernel),
            reconciler: Arc::new(reconciler),
            timestamp_provider: default_timestamp_provider,
            row_write_limits: Arc::new((
                AtomicUsize::new(MAX_ROW_PAYLOAD_BYTES),
                AtomicUsize::new(MAX_ROW_HISTORY_BYTES),
            )),
        }
    }
}

impl<K, R> Engine<K, R> {
    #[cfg(feature = "std")]
    pub fn new(kernel: K, reconciler: R) -> Self {
        Self::from((kernel, reconciler))
    }

    /// Accesses the underlying storage for backend-specific operations.
    #[must_use]
    pub fn kernel(&self) -> &K {
        &self.kernel
    }

    #[must_use]
    pub fn reconciler(&self) -> &R {
        &self.reconciler
    }

    #[must_use]
    pub fn row_write_limits(&self) -> RowWriteLimits {
        RowWriteLimits {
            max_row_payload_bytes: self.row_write_limits.0.load(Ordering::Relaxed),
            max_row_history_bytes: self.row_write_limits.1.load(Ordering::Relaxed),
        }
    }

    pub fn set_row_write_limits(&self, limits: RowWriteLimits) {
        self.row_write_limits
            .0
            .store(limits.max_row_payload_bytes, Ordering::Relaxed);
        self.row_write_limits
            .1
            .store(limits.max_row_history_bytes, Ordering::Relaxed);
    }

    #[must_use]
    pub fn with_row_write_limits(self, limits: RowWriteLimits) -> Self {
        self.set_row_write_limits(limits);
        self
    }

    pub fn with_timestamp_provider(
        kernel: K,
        reconciler: R,
        timestamp_provider: TimestampProvider,
    ) -> Self {
        Self {
            kernel: Arc::new(kernel),
            reconciler: Arc::new(reconciler),
            timestamp_provider,
            row_write_limits: Arc::new((
                AtomicUsize::new(MAX_ROW_PAYLOAD_BYTES),
                AtomicUsize::new(MAX_ROW_HISTORY_BYTES),
            )),
        }
    }
}

#[allow(
    missing_debug_implementations,
    reason = "kernel transactions and codecs do not require Debug"
)]
pub struct EngineTransaction<K, R>
where
    K: Kernel,
    R: RowCodec + MaybeSend + MaybeSync,
{
    engine: Engine<K, R>,
    transaction: Option<Box<SqlTransaction<K::WriteTransaction>>>,
    changes: Vec<crate::Change>,
    failed: bool,
}

impl<K, R> EngineTransaction<K, R>
where
    K: Kernel,
    R: RowCodec + MaybeSend + MaybeSync,
{
    /// Configures one cumulative native read budget.
    ///
    /// # Errors
    ///
    /// Returns an error for a closed or aborted transaction, or unsupported limits.
    pub fn set_read_limits(&mut self, entries: usize, bytes: usize) -> EngineResult<()> {
        if self.failed {
            return Err(EngineError::InvalidQuery("Transaction is aborted"));
        }
        self.transaction
            .as_mut()
            .ok_or(EngineError::InvalidQuery("Transaction is closed"))?
            .set_read_limits(entries, bytes)
    }

    /// Uses the same user primary-key tuple as [`Engine::row_conflicts`].
    ///
    /// # Errors
    ///
    /// Returns an error for a closed or aborted transaction or failed storage reads.
    pub async fn row_conflicts(&mut self, table: &str, key: &Row) -> EngineResult<Vec<String>> {
        if self.failed {
            return Err(EngineError::InvalidQuery("Transaction is aborted"));
        }
        let transaction = self
            .transaction
            .as_mut()
            .ok_or(EngineError::InvalidQuery("Transaction is closed"))?;
        conflicted_row_columns(
            &transaction.inner,
            self.engine.reconciler.as_ref(),
            table,
            key,
            &mut transaction.catalog,
        )
        .await
    }

    /// Uses user primary-key values in table-column order, as in [`Engine::row_conflicts`].
    ///
    /// # Errors
    ///
    /// Returns an error for a closed or aborted transaction or failed storage reads.
    pub async fn row_conflict_values(
        &self,
        table: &str,
        key: &Row,
    ) -> EngineResult<Vec<(String, Vec<Value>)>> {
        if self.failed {
            return Err(EngineError::InvalidQuery("Transaction is aborted"));
        }
        let transaction = self
            .transaction
            .as_deref()
            .ok_or(EngineError::InvalidQuery("Transaction is closed"))?;
        conflicted_row_values(transaction, self.engine.reconciler.as_ref(), table, key).await
    }

    /// Executes statements in this transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for a closed transaction, failed execution, or exceeded read budget.
    pub async fn execute(&mut self, statements: Vec<Statement>) -> EngineResult<Vec<QueryResult>> {
        if self.failed {
            return Err(EngineError::InvalidQuery("Transaction is aborted"));
        }
        let transaction = self
            .transaction
            .as_mut()
            .ok_or(EngineError::InvalidQuery("Transaction is closed"))?;
        let result = Box::pin(execute_in_transaction(
            &self.engine,
            transaction,
            statements,
            &mut self.changes,
        ))
        .await;
        // Codec adapters may erase storage error categories; the transaction owns budget exhaustion.
        let result = if transaction.read_limit_exceeded() {
            Err(EngineError::LimitExceeded)
        } else {
            result
        };
        match result {
            Ok(results) => Ok(results),
            Err(error) => {
                self.failed = true;
                Err(error)
            }
        }
    }

    /// Translates and executes one SQL string in this transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for translation or execution failure.
    pub async fn translate_and_execute<T>(
        &mut self,
        query: &str,
        translator: &T,
    ) -> EngineResult<Vec<QueryResult>>
    where
        T: Translator + MaybeSync,
    {
        let statements = translator.translate(query).await?;
        self.execute(statements).await
    }

    /// Translates and executes one parameterized SQL string in this transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for translation or execution failure.
    pub async fn translate_and_execute_with_params<T>(
        &mut self,
        query: &str,
        params: Option<&QueryParams>,
        translator: &T,
    ) -> EngineResult<Vec<QueryResult>>
    where
        T: Translator + MaybeSync,
    {
        let statements = translator.translate_with_params(query, params).await?;
        self.execute(statements).await
    }

    /// Commits this transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for an aborted or closed transaction, rollback failure, or commit failure.
    pub async fn commit(mut self) -> EngineResult<()> {
        let transaction = self
            .transaction
            .take()
            .ok_or(EngineError::InvalidQuery("Transaction is closed"))?;
        if self.failed {
            transaction.rollback().await?;
            return Err(EngineError::InvalidQuery(
                "Cannot commit an aborted transaction",
            ));
        }

        #[cfg(feature = "std")]
        return transaction.commit().await;
        #[cfg(not(feature = "std"))]
        return transaction.commit().await;
    }

    /// Rolls back this transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for a closed transaction or rollback failure.
    pub async fn rollback(mut self) -> EngineResult<()> {
        let transaction = self
            .transaction
            .take()
            .ok_or(EngineError::InvalidQuery("Transaction is closed"))?;
        transaction.rollback().await
    }
}

impl<K, R> Engine<K, R>
where
    K: Kernel,
    R: RowCodec + MaybeSend + MaybeSync,
{
    #[cfg(feature = "std")]
    #[must_use]
    pub fn subscribe_changes(&self) -> Option<btree::ChangeSubscription> {
        self.kernel.subscribe_changes()
    }

    #[cfg(feature = "std")]
    #[must_use]
    pub fn subscribe_local_commits(&self) -> Option<btree::ChangeSubscription> {
        self.kernel.subscribe_local_commits()
    }

    #[cfg(feature = "std")]
    #[must_use]
    pub fn change_signal(&self) -> Option<btree::ChangeSignal> {
        self.kernel.change_signal()
    }

    /// Starts an engine write transaction.
    ///
    /// # Errors
    ///
    /// Returns an error when the kernel cannot begin a transaction.
    pub async fn transaction(&self) -> EngineResult<EngineTransaction<K, R>> {
        Ok(EngineTransaction {
            engine: self.clone(),
            transaction: Some(Box::new(SqlTransaction {
                inner: self.kernel.write_transaction().await?,
                catalog: None,
            })),
            changes: Vec::new(),
            failed: false,
        })
    }

    /// Observes schemas and raw catalog states in one fresh read transaction.
    /// Tables retain input order and duplicates. `None` discovers live winning index
    /// definitions belonging to the requested tables; `Some` inspects only the named
    /// indices, in input order, and rejects missing indices.
    /// Raw states include tombstones so callers can validate catalog history membership.
    ///
    /// # Errors
    ///
    /// Returns an error for missing indices, invalid catalog state, or storage failure.
    pub async fn observe_schema(
        &self,
        tables: &[&str],
        indices: Option<&[&str]>,
    ) -> EngineResult<SchemaObservation> {
        let transaction = self.kernel.read_transaction().await?;
        observe_schema(&transaction, self.reconciler.as_ref(), tables, indices).await
    }

    /// Reads one index definition.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing index or storage failure.
    pub async fn index_schema(&self, name: &str) -> EngineResult<IndexSchema> {
        let transaction = self.kernel.read_transaction().await?;
        let schema = index_schema(&transaction, self.reconciler.as_ref(), name, None).await?;
        schema
            .map(|(_, schema)| schema)
            .ok_or(EngineError::InvalidQuery("Index not found"))
    }

    /// Looks up one row through an index.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid index key or storage failure.
    pub async fn index_lookup(&self, name: &str, values: &Row) -> EngineResult<Option<Row>> {
        let transaction = self.kernel.read_transaction().await?;
        let row = index_lookup(&transaction, self.reconciler.as_ref(), name, values).await?;
        Ok(row.map(|(_, row)| row))
    }

    /// Reads one table definition.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing table or storage failure.
    pub async fn table_schema(&self, name: &str) -> EngineResult<TableSchema> {
        let transaction = self.kernel.read_transaction().await?;
        table_schema(&transaction, self.reconciler.as_ref(), name).await
    }

    /// Creates a table.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid schema, an existing table, or execution failure.
    pub async fn create_table(&self, table_schema: TableSchema) -> EngineResult<()> {
        self.execute(vec![Statement::DataDefinition(
            query::DataDefinition::CreateTable {
                schema: table_schema,
                if_not_exists: false,
            },
        )])
        .await?;
        Ok(())
    }

    /// Drops a table.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing table or execution failure.
    pub async fn drop_table(&self, table_name: &str) -> EngineResult<()> {
        self.execute(vec![Statement::DataDefinition(
            query::DataDefinition::DropTable {
                table_name: String::from(table_name),
                if_exists: false,
            },
        )])
        .await?;
        Ok(())
    }

    /// Translates and executes one parameterized SQL string.
    ///
    /// # Errors
    ///
    /// Returns an error for translation or execution failure.
    pub async fn translate_and_execute_with_params<T>(
        &self,
        query: &str,
        params: Option<&QueryParams>,
        translator: &T,
    ) -> EngineResult<Vec<QueryResult>>
    where
        T: Translator + MaybeSync,
    {
        let statements = translator.translate_with_params(query, params).await?;
        self.execute(statements).await
    }

    /// Translates and executes one SQL string.
    ///
    /// # Errors
    ///
    /// Returns an error for translation or execution failure.
    pub async fn translate_and_execute<T>(
        &self,
        query: &str,
        translator: &T,
    ) -> EngineResult<Vec<QueryResult>>
    where
        T: Translator + MaybeSync,
    {
        let statements = translator.translate(query).await?;
        self.execute(statements).await
    }

    /// Translates a query and decodes its single result into typed rows.
    ///
    /// # Errors
    ///
    /// Returns an error for translation, execution, missing results, or row decoding failure.
    ///
    /// # Panics
    ///
    /// Panics if the result list is unexpectedly empty after its length check.
    pub async fn translate_and_select<T, U>(
        &self,
        query: &str,
        translator: &T,
    ) -> EngineResult<Vec<U>>
    where
        T: Translator + MaybeSync,
        U: FromRow,
    {
        let mut results = self.translate_and_execute(query, translator).await?;
        if results.len() != 1 {
            return Err(EngineError::InvalidQuery("Expected one query result"));
        }
        results
            .pop()
            .expect("result length was checked")
            .rows_as()
            .map_err(EngineError::custom)
    }

    /// Executes statements in a new transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for execution or transaction failure.
    pub async fn execute(&self, statements: Vec<Statement>) -> EngineResult<Vec<QueryResult>> {
        execute_statement(self, statements).await
    }

    /// Apply an inbound change from push-based sync.
    /// This is used by the push-sync protocol to apply remote changes.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid changes, commit failure, or rollback failure.
    #[cfg(feature = "std")]
    pub async fn apply_inbound_change(
        &self,
        table: &str,
        row: Uuid,
        change_id: &DocumentChangeId,
        payload: &[u8],
    ) -> EngineResult<()>
    where
        K: Kernel,
        R: RowReconciler + MaybeSend + MaybeSync,
    {
        crate::validate_row_id(table, &row)?;
        let mut transaction = self.kernel.write_transaction().await?;
        let result = async {
            let (old, new) = self
                .reconciler
                .apply_change(&mut transaction, table, row, change_id, payload)
                .await?;
            if crate::catalog_table_for_storage(table).is_none()
                && active_user_row(&transaction, self.reconciler.as_ref(), table, &row).await?
            {
                update_row(
                    &mut transaction,
                    self.reconciler.as_ref(),
                    table,
                    row,
                    old.as_ref(),
                    new.as_ref(),
                    false,
                )
                .await?;
            }
            Ok(())
        }
        .await;
        match result {
            Ok(()) => {
                transaction
                    .commit_with_origin(crate::CommitOrigin::RemoteSync)
                    .await
            }
            Err(e) => {
                transaction.rollback().await?;
                Err(e)
            }
        }
    }

    /// Keys contain user primary-key values in table-column order, independent of index order.
    /// Missing keys return no conflicts; internal row identities are not accepted as natural keys.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or catalog failure.
    pub async fn row_conflicts(&self, table_name: &str, key: &Row) -> EngineResult<Vec<String>> {
        let transaction = self.kernel.read_transaction().await?;
        conflicted_row_columns(
            &transaction,
            self.reconciler.as_ref(),
            table_name,
            key,
            &mut None,
        )
        .await
    }

    /// Inspects keys in input order using one fresh snapshot.
    /// Empty input is a no-op; the first error aborts inspection without partial results.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or catalog failure.
    pub async fn row_conflicts_batch(
        &self,
        table_name: &str,
        keys: &[Row],
    ) -> EngineResult<Vec<Vec<String>>> {
        let transaction = self.kernel.read_transaction().await?;
        conflicted_rows_columns(
            &transaction,
            self.reconciler.as_ref(),
            table_name,
            keys,
            &mut None,
        )
        .await
    }

    /// Uses user primary-key values in table-column order, as in [`Engine::row_conflicts`].
    ///
    /// # Errors
    ///
    /// Returns an error for storage or catalog failure.
    pub async fn row_conflict_values(
        &self,
        table_name: &str,
        key: &Row,
    ) -> EngineResult<Vec<(String, Vec<Value>)>> {
        let transaction = self.kernel.read_transaction().await?;
        conflicted_row_values(&transaction, self.reconciler.as_ref(), table_name, key).await
    }

    /// Resolves a row by its user primary-key values in table-column order.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid values, commit failure, or rollback failure.
    pub async fn resolve_row(
        &self,
        table_name: &str,
        key: &Row,
        values: Vec<(String, Value)>,
    ) -> EngineResult<()> {
        let mut transaction = self.kernel.write_transaction().await?;
        let result = resolve_conflicted_row(
            &mut transaction,
            self.reconciler.as_ref(),
            self.timestamp_provider,
            self.row_write_limits(),
            table_name,
            key,
            values,
        )
        .await;
        match result {
            Ok(()) => transaction.commit().await,
            Err(error) => {
                transaction.rollback().await?;
                Err(error)
            }
        }
    }
}
