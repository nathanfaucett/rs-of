#[cfg(any(
    feature = "redb",
    feature = "in-memory",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"),
    feature = "sync"
))]
#[cfg(not(feature = "std"))]
use alloc::{string::String, vec::Vec};

#[cfg(not(feature = "redb"))]
use core::future::ready;
use core::{fmt, pin::Pin};

#[cfg(any(feature = "redb", feature = "server", feature = "sync"))]
use std::io;
#[cfg(all(feature = "server", unix))]
use std::path::PathBuf;
#[cfg(feature = "server")]
use std::{error::Error as StdError, net::SocketAddr};
#[cfg(feature = "redb")]
use std::{path::Path, sync::Arc};

use crate::error::from_engine;
use engine::Engine;
#[cfg(any(
    feature = "redb",
    feature = "in-memory",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"),
))]
use engine::EngineTransaction;
#[cfg(feature = "in-memory")]
use engine::InMemoryKernel;
use query::QueryError;
use query::{QueryParams, QueryResult, Statement, Translator};
#[cfg(feature = "server")]
use sql_server::EngineExecutor;

use value::{FromRow, Row, Value};

#[cfg(feature = "postgres-wire")]
mod postgres_wire;

// Keep concrete engine conflict futures out of the caller's poll frame during construction.
#[cfg(any(
    feature = "redb",
    feature = "in-memory",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
))]
#[inline(never)]
fn conflict_stage<F: Future>(make: impl FnOnce() -> F) -> Pin<Box<F>> {
    Box::pin(make())
}

#[cfg(any(
    feature = "redb",
    feature = "in-memory",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"),
    feature = "sync"
))]
use engine_automerge::AutomergeRowCodec;

#[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
use engine_indexeddb::IndexedDbKernel;
#[cfg(feature = "redb")]
use engine_redb::{RedbKernel, SharedHost, shared_internal};

/// An application-facing database using the Automerge row codec.
///
/// See [hosting](index.html#hosting), [sync sessions](index.html#sync-sessions), and
/// [publication](index.html#publication) for operations by purpose.
///
/// For a single UUID primary key, omit the key or use `DEFAULT` on insert to
/// generate an RFC `UUIDv7`. Use `RETURNING` to read it. Explicit keys are rejected
/// for both embedded and remote Clients. Natural and composite keys are unchanged.
/// Keys are immutable and tombstoned keys cannot revive.
///
/// Replication retains peer `UUIDv7` identities.
///
/// Concrete engines, codecs, kernels, and backend handles are not part of the SQL facade:
/// ```compile_fail
/// use ofdb_sql::{AutomergeRowCodec, Engine, Kernel, RedbKernel};
/// ```
/// The shared host is not a raw storage handle:
/// ```compile_fail
/// use ofdb_sql::{SharedDatabase, SharedNamespace};
/// ```
#[derive(Clone, Debug)]
pub struct Database {
    backend: DatabaseBackend,
    #[cfg(feature = "redb")]
    change_epoch: uuid::Uuid,
    #[cfg(feature = "sync")]
    changes: Option<btree::ChangeSignal>,
}

#[derive(Clone)]
enum DatabaseBackend {
    #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
    IndexedDb(Engine<IndexedDbKernel, AutomergeRowCodec>),
    #[cfg(feature = "redb")]
    File(engine_redb::NativeResource<Engine<RedbKernel, AutomergeRowCodec>>),
    #[cfg(feature = "in-memory")]
    InMemory(Engine<InMemoryKernel, AutomergeRowCodec>),
}

impl fmt::Debug for DatabaseBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Self::IndexedDb(_) => f.debug_tuple("IndexedDb").field(&"...").finish(),
            #[cfg(feature = "redb")]
            Self::File(_) => f.debug_tuple("File").field(&"...").finish(),
            #[cfg(feature = "in-memory")]
            Self::InMemory(_) => f.debug_tuple("InMemory").field(&"...").finish(),
        }
    }
}

pub enum EmbeddedTransaction {
    #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
    IndexedDb(EngineTransaction<IndexedDbKernel, AutomergeRowCodec>),
    #[cfg(feature = "redb")]
    File(
        engine_redb::NativeTransaction<
            Engine<RedbKernel, AutomergeRowCodec>,
            Box<EngineTransaction<RedbKernel, AutomergeRowCodec>>,
        >,
    ),
    #[cfg(feature = "in-memory")]
    InMemory(Box<EngineTransaction<InMemoryKernel, AutomergeRowCodec>>),
}

impl EmbeddedTransaction {
    #[cfg(feature = "redb")]
    pub(crate) async fn set_read_limits(&mut self, entries: usize, bytes: usize) -> SqlResult<()> {
        match self {
            Self::File(transaction) => transaction
                .read()
                .await
                .map_err(native_error)?
                .set_read_limits(entries, bytes)
                .map_err(from_engine),
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Self::IndexedDb(transaction) => transaction
                .set_read_limits(entries, bytes)
                .map_err(from_engine),
            #[cfg(feature = "in-memory")]
            Self::InMemory(transaction) => transaction
                .set_read_limits(entries, bytes)
                .map_err(from_engine),
        }
    }

    #[cfg(not(feature = "redb"))]
    pub(crate) fn set_read_limits(
        &mut self,
        entries: usize,
        bytes: usize,
    ) -> impl Future<Output = SqlResult<()>> {
        ready(match self {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Self::IndexedDb(transaction) => transaction
                .set_read_limits(entries, bytes)
                .map_err(from_engine),
            #[cfg(feature = "in-memory")]
            Self::InMemory(transaction) => transaction
                .set_read_limits(entries, bytes)
                .map_err(from_engine),
        })
    }

    pub(crate) async fn row_conflicts(&mut self, table: &str, key: &Row) -> SqlResult<Vec<String>> {
        match self {
            #[cfg(feature = "redb")]
            Self::File(transaction) => {
                let mut transaction = transaction.read().await.map_err(native_error)?;
                conflict_stage(|| transaction.row_conflicts(table, key))
                    .await
                    .map_err(from_engine)
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Self::IndexedDb(transaction) => {
                conflict_stage(|| transaction.row_conflicts(table, key))
                    .await
                    .map_err(from_engine)
            }
            #[cfg(feature = "in-memory")]
            Self::InMemory(transaction) => conflict_stage(|| transaction.row_conflicts(table, key))
                .await
                .map_err(from_engine),
        }
    }

    pub(crate) async fn row_conflict_values(
        &self,
        table: &str,
        key: &Row,
    ) -> SqlResult<Vec<(String, Vec<Value>)>> {
        match self {
            #[cfg(feature = "redb")]
            Self::File(transaction) => {
                let transaction = transaction.read().await.map_err(native_error)?;
                conflict_stage(|| transaction.row_conflict_values(table, key))
                    .await
                    .map_err(from_engine)
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Self::IndexedDb(transaction) => {
                conflict_stage(|| transaction.row_conflict_values(table, key))
                    .await
                    .map_err(from_engine)
            }
            #[cfg(feature = "in-memory")]
            Self::InMemory(transaction) => {
                conflict_stage(|| transaction.row_conflict_values(table, key))
                    .await
                    .map_err(from_engine)
            }
        }
    }

    pub(crate) async fn execute(
        &mut self,
        statements: Vec<Statement>,
    ) -> SqlResult<Vec<QueryResult>> {
        match self {
            #[cfg(feature = "redb")]
            Self::File(transaction) => transaction
                .read()
                .await
                .map_err(native_error)?
                .execute(statements)
                .await
                .map_err(from_engine),
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Self::IndexedDb(transaction) => {
                transaction.execute(statements).await.map_err(from_engine)
            }
            #[cfg(feature = "in-memory")]
            Self::InMemory(transaction) => {
                transaction.execute(statements).await.map_err(from_engine)
            }
        }
    }

    pub(crate) async fn execute_translated<F>(
        &mut self,
        translation: F,
    ) -> SqlResult<Vec<QueryResult>>
    where
        F: Future<Output = SqlResult<Vec<Statement>>>,
    {
        match self {
            #[cfg(feature = "redb")]
            Self::File(transaction) => {
                let mut transaction = transaction.read().await.map_err(native_error)?;
                transaction
                    .execute(translation.await?)
                    .await
                    .map_err(from_engine)
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Self::IndexedDb(transaction) => transaction
                .execute(translation.await?)
                .await
                .map_err(from_engine),
            #[cfg(feature = "in-memory")]
            Self::InMemory(transaction) => transaction
                .execute(translation.await?)
                .await
                .map_err(from_engine),
        }
    }

    pub async fn commit(self) -> SqlResult<()> {
        match self {
            #[cfg(feature = "redb")]
            Self::File(transaction) => {
                let (_admitted, transaction) = transaction.take().await.map_err(native_error)?;
                transaction.commit().await.map_err(from_engine)
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Self::IndexedDb(transaction) => transaction.commit().await.map_err(from_engine),
            #[cfg(feature = "in-memory")]
            Self::InMemory(transaction) => transaction.commit().await.map_err(from_engine),
        }
    }

    pub async fn rollback(self) -> SqlResult<()> {
        match self {
            #[cfg(feature = "redb")]
            Self::File(transaction) => {
                let (_admitted, transaction) = transaction.take().await.map_err(native_error)?;
                transaction.rollback().await.map_err(from_engine)
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            Self::IndexedDb(transaction) => transaction.rollback().await.map_err(from_engine),
            #[cfg(feature = "in-memory")]
            Self::InMemory(transaction) => transaction.rollback().await.map_err(from_engine),
        }
    }
}

type SqlResult<T> = Result<T, QueryError>;

macro_rules! database_call {
    ($database:expr, |$engine:ident| $body:expr) => {{
        match &$database.backend {
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => {
                let admitted = resource.read().await.map_err(native_error)?;
                let $engine = &*admitted;
                let result = $body.map_err(from_engine);
                drop(admitted);
                result
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb($engine) => $body.map_err(from_engine),
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory($engine) => $body.map_err(from_engine),
        }
    }};
}

impl Database {
    /// Fences history exchange and publication on an issued native handle, without
    /// removing its data or revoking existing query clients. The Resource owner
    /// must prevent new opens after logical deletion.
    #[cfg(feature = "redb")]
    pub fn fence_history_sync(&self) {
        match &self.backend {
            DatabaseBackend::File(resource) => resource.fence_sessions(),
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(_) => (),
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(_) => (),
        }
    }

    /// Shared hosts permanently fence and remove only the selected namespace, never the host file.
    /// Dedicated files permanently fence issued handles and opens, drain admitted operations,
    /// cancels sessions, rolls back idle transactions, then removes this dedicated file.
    /// Native hosting is not managed: an owner that attempted native hosting returns Unsupported.
    /// Unix-only; callers must exclusively own the pathname and marker namespace.
    /// The permanent `.ofdb-retired` marker is retained, including after success.
    ///
    /// # Errors
    ///
    /// Returns an error for a non-native backend or a lifecycle/filesystem failure.
    #[cfg(feature = "redb")]
    pub async fn retire_and_remove(&self) -> io::Result<()> {
        let result = match &self.backend {
            DatabaseBackend::File(resource) => resource.retire_and_remove().await,
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "not a native resource",
            )),
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(_) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "not a native resource",
            )),
        };
        #[cfg(feature = "sync")]
        if result.is_ok()
            && let Some(signal) = &self.changes
        {
            signal.close();
        }
        result
    }

    /// Resumes cleanup of a permanently retired file, refusing live native owners.
    ///
    /// # Errors
    ///
    /// Returns an error if the retired file cannot be removed or still has a live owner.
    #[cfg(feature = "redb")]
    pub fn remove_retired(path: impl AsRef<Path>) -> io::Result<()> {
        engine_redb::remove_retired(path)
    }

    /// Returns configured local row write limits.
    ///
    /// # Errors
    ///
    /// Returns an error if the native resource is unavailable.
    pub fn row_write_limits(&self) -> SqlResult<engine::RowWriteLimits> {
        match &self.backend {
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => resource
                .inspect(engine::Engine::row_write_limits)
                .map_err(native_error),
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => Ok(engine.row_write_limits()),
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => Ok(engine.row_write_limits()),
        }
    }

    /// Updates local row write limits for subsequent SQL writes on this database handle.
    ///
    /// # Errors
    ///
    /// Returns an error if the native resource is unavailable.
    pub fn set_row_write_limits(&self, limits: engine::RowWriteLimits) -> SqlResult<()> {
        match &self.backend {
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => resource
                .inspect(|engine| engine.set_row_write_limits(limits))
                .map_err(native_error),
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                engine.set_row_write_limits(limits);
                Ok(())
            }
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => {
                engine.set_row_write_limits(limits);
                Ok(())
            }
        }
    }

    /// Returns an opaque process-local watermark for a native SQL copy.
    ///
    /// # Errors
    ///
    /// Returns an error if the native copy is unavailable.
    #[cfg(feature = "redb")]
    pub fn change_watermark(&self) -> SqlResult<Option<String>> {
        match &self.backend {
            DatabaseBackend::File(resource) => resource
                .inspect(|engine| {
                    Some(format!(
                        "{}:{}",
                        self.change_epoch,
                        engine.kernel().change_revision()
                    ))
                })
                .map_err(native_error),
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(_) => Ok(None),
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(_) => Ok(None),
        }
    }

    /// Creates the sync-owned lifecycle for committed changes, including remote apply.
    /// Use `ChangeSubscription::changed`, `pending`, and `acknowledge` to observe committed changes.
    /// Merge with a KV subscription to reconcile both stores in one callback.
    ///
    /// # Errors
    ///
    /// Returns an error if this database has no committed-change subscription.
    #[cfg(feature = "sync")]
    pub fn sync_changes(&self) -> io::Result<sync::ChangeSubscription> {
        self.changes
            .clone()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::Unsupported,
                    "committed changes require a persistent database",
                )
            })
            .map(|signal| signal.subscribe().into())
    }

    /// Subscribes only to non-empty local-client commits (excluding `RemoteSync` and `LocalMetadata`).
    ///
    /// # Errors
    ///
    /// Returns an error if this database has no committed-change subscription.
    #[cfg(feature = "sync")]
    pub fn subscribe_local_commits(&self) -> io::Result<sync::ChangeSubscription> {
        self.changes
            .clone()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::Unsupported,
                    "committed changes require a persistent database",
                )
            })
            .map(|signal| signal.subscribe_local_commits().into())
    }

    /// The rows changed since `watermark`, or `None` if this copy cannot tell.
    ///
    /// # Errors
    ///
    /// Returns an error if the database catalog cannot be read.
    #[cfg(all(feature = "redb", feature = "validated-history"))]
    pub(crate) async fn changes_since(
        &self,
        watermark: &str,
    ) -> SqlResult<Option<history::SyncSelection>> {
        let Some(revision) = watermark
            .rsplit_once(':')
            .filter(|(epoch, _)| *epoch == self.change_epoch.to_string())
            .and_then(|(_, revision)| revision.parse().ok())
        else {
            return Ok(None);
        };
        let Some(signal) = &self.changes else {
            return Ok(None);
        };
        let mut changes = sync::ChangeSubscription::from(signal.subscribe_since(revision));
        self.committed_invalidations(&changes.pending())
            .await
            .map(Some)
    }

    /// Translates captured `ChangeWork` into a `SyncSelection`.
    ///
    /// Empty work after an established cursor returns an empty `SyncSelection::Selected`.
    /// Ring gaps, new subscriptions, and catalog DDL return `SyncSelection::All`.
    ///
    /// # Errors
    ///
    /// Returns an error if the database catalog cannot be read.
    #[cfg(feature = "validated-history")]
    pub async fn committed_invalidations(
        &self,
        work: &sync::ChangeWork,
    ) -> SqlResult<history::SyncSelection> {
        let invalidations = database_call!(self, |engine| {
            Box::pin(engine_automerge::committed_invalidations(engine, work)).await
        })?;
        let mut tables = Vec::new();
        let mut rows = Vec::new();
        for invalidation in invalidations {
            match invalidation {
                engine_automerge::SqlInvalidation::All => {
                    return Ok(history::SyncSelection::All);
                }
                engine_automerge::SqlInvalidation::Table(table) => tables.push(table),
                engine_automerge::SqlInvalidation::Row { table, row } => {
                    rows.push(history::SyncKey::Row { table, row });
                }
            }
        }
        Ok(history::SyncSelection::Selected { tables, rows })
    }

    /// Observe durable IndexedDB mutations from this WASM runtime, including tombstones.
    /// The subscription keeps no database connection open and carries no SQL payloads.
    #[must_use]
    #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
    pub fn subscribe_commits(&self) -> Option<btree::ChangeSubscription> {
        match &self.backend {
            DatabaseBackend::IndexedDb(engine) => engine.subscribe_changes(),
            #[allow(unreachable_patterns)]
            _ => None,
        }
    }

    /// Calls `inspect` synchronously while the IndexedDB commit revision is fixed.
    /// # Errors
    /// Returns an error for another backend or on a failed revision read.
    #[cfg(all(
        feature = "wasm",
        feature = "indexeddb",
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    pub async fn inspect_commit_revision<T: 'static>(
        &self,
        inspect: impl FnOnce(u64) -> T + 'static,
    ) -> SqlResult<T> {
        match &self.backend {
            DatabaseBackend::IndexedDb(engine) => engine
                .kernel()
                .inspect_revision(inspect)
                .await
                .map_err(from_engine),
            _ => Err(from_engine(engine::EngineError::Unsupported(
                "Commit revision requires IndexedDB",
            ))),
        }
    }

    /// Calls `inspect` synchronously while the IndexedDB logical commit revision is fixed.
    /// # Errors
    /// Returns an error for another backend or on a failed revision read.
    #[cfg(all(
        feature = "wasm",
        feature = "indexeddb",
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    pub async fn inspect_logical_commit_revision<T: 'static>(
        &self,
        local_only: bool,
        inspect: impl FnOnce(u64) -> T + 'static,
    ) -> SqlResult<T> {
        match &self.backend {
            DatabaseBackend::IndexedDb(engine) => engine
                .kernel()
                .inspect_logical_revision(local_only, inspect)
                .await
                .map_err(from_engine),
            _ => Err(from_engine(engine::EngineError::Unsupported(
                "Logical commit revision requires IndexedDB",
            ))),
        }
    }

    /// Opens origin-scoped browser persistence. Never falls back to memory.
    /// Transactions materialize the whole database; stale writes fail without retry.
    #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
    pub async fn open_indexeddb(name: &str) -> SqlResult<Self> {
        let kernel = IndexedDbKernel::open(name).await.map_err(from_engine)?;
        let engine = Engine::new(kernel, AutomergeRowCodec::new());
        #[cfg(feature = "sync")]
        let changes = engine.change_signal();
        Ok(Self {
            backend: DatabaseBackend::IndexedDb(engine),
            #[cfg(feature = "redb")]
            change_epoch: uuid::Uuid::new_v4(),
            #[cfg(feature = "sync")]
            changes,
        })
    }

    #[must_use]
    pub fn client(&self) -> crate::Client {
        crate::Client::embedded(self.clone())
    }

    /// Opens an isolated SQL catalog in a shared host. Retirement removes only this namespace.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace or native resource cannot be opened.
    #[cfg(feature = "redb")]
    pub fn open_shared(host: &SharedHost, name: &str) -> SqlResult<Self> {
        let namespace = shared_internal::namespace(host, &alloc::format!("sql:{name}"))
            .map_err(native_error)?;
        Self::from_shared_namespace(namespace)
    }

    /// Opens a shared SQL namespace only if it already has a physical SQL catalog.
    /// # Errors
    /// Returns an error if the namespace cannot be read or is retired.
    #[cfg(feature = "redb")]
    pub fn open_shared_existing(host: &SharedHost, name: &str) -> SqlResult<Option<Self>> {
        let namespace = shared_internal::namespace(host, &alloc::format!("sql:{name}"))
            .map_err(native_error)?;
        if !namespace
            .has_table(&alloc::format!("sql:{}", engine::ENGINE_TABLES_STORAGE))
            .map_err(native_error)?
        {
            return Ok(None);
        }
        Self::from_shared_namespace(namespace).map(Some)
    }

    #[cfg(feature = "redb")]
    fn from_shared_namespace(namespace: shared_internal::SharedNamespace) -> SqlResult<Self> {
        let kernel = RedbKernel::namespaced(namespace.clone());
        let resource = engine_redb::NativeResource::new_shared(
            namespace,
            Engine::new(kernel, AutomergeRowCodec::new()),
        )
        .map_err(native_error)?;
        #[cfg(feature = "sync")]
        let changes = resource
            .inspect(engine::Engine::change_signal)
            .map_err(native_error)?;
        Ok(Self {
            backend: DatabaseBackend::File(resource),
            #[cfg(feature = "redb")]
            change_epoch: uuid::Uuid::new_v4(),
            #[cfg(feature = "sync")]
            changes,
        })
    }

    /// Opens or initializes native persistence. Use `open_existing` for acknowledged resources.
    ///
    /// # Errors
    ///
    /// Returns an error if the database cannot be opened or initialized.
    #[cfg(feature = "redb")]
    pub fn open(path: impl AsRef<Path>) -> SqlResult<Self> {
        Self::open_native(path.as_ref(), true, None)
    }

    /// Validates and opens existing native persistence without creating or initializing it.
    ///
    /// # Errors
    ///
    /// Returns an error if the existing database cannot be validated or opened.
    #[cfg(feature = "redb")]
    pub fn open_existing(path: impl AsRef<Path>) -> SqlResult<Self> {
        Self::open_native(path.as_ref(), false, None)
    }

    /// Opens a managed Replica with an owner check that also runs before dedicated staging.
    ///
    /// # Errors
    ///
    /// Returns an error if the owner location check or native database open fails.
    #[cfg(feature = "redb")]
    pub fn open_replica(
        path: impl AsRef<Path>,
        create: bool,
        check: impl Fn() -> io::Result<()> + Send + Sync + 'static,
    ) -> SqlResult<Self> {
        Self::open_native(path.as_ref(), create, Some(Box::new(check)))
    }

    #[cfg(feature = "redb")]
    fn open_native(
        path: &Path,
        create: bool,
        check: Option<Box<dyn Fn() -> io::Result<()> + Send + Sync>>,
    ) -> SqlResult<Self> {
        if let Some(check) = &check {
            check().map_err(native_error)?;
        }
        let database = engine_redb::open_unretired(path, create).map_err(native_error)?;
        let database = engine_redb::RedbDatabase::new(Arc::new(database));
        let resource = engine_redb::NativeResource::new_checked(
            path,
            Engine::new(
                RedbKernel::from_database(database),
                AutomergeRowCodec::new(),
            ),
            check,
        )
        .map_err(native_error)?;
        #[cfg(feature = "sync")]
        let changes = resource
            .inspect(engine::Engine::change_signal)
            .map_err(native_error)?;
        Ok(Self {
            backend: DatabaseBackend::File(resource),
            #[cfg(feature = "redb")]
            change_epoch: uuid::Uuid::new_v4(),
            #[cfg(feature = "sync")]
            changes,
        })
    }

    #[cfg(feature = "in-memory")]
    #[must_use]
    pub fn in_memory() -> Self {
        let kernel = InMemoryKernel::new();
        let engine = Engine::new(kernel, AutomergeRowCodec::new());
        #[cfg(feature = "sync")]
        let changes = engine.change_signal();
        Self {
            backend: DatabaseBackend::InMemory(engine),
            #[cfg(feature = "redb")]
            change_epoch: uuid::Uuid::new_v4(),
            #[cfg(feature = "sync")]
            changes,
        }
    }

    pub(crate) async fn begin_transaction(&self) -> SqlResult<EmbeddedTransaction> {
        match &self.backend {
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => {
                let engine = resource.read().await.map_err(native_error)?;
                let transaction = engine.transaction().await.map_err(from_engine)?;
                Ok(EmbeddedTransaction::File(
                    resource.transaction(Box::new(transaction)),
                ))
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => engine
                .transaction()
                .await
                .map(EmbeddedTransaction::IndexedDb)
                .map_err(from_engine),
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => engine
                .transaction()
                .await
                .map(|tx| EmbeddedTransaction::InMemory(Box::new(tx)))
                .map_err(from_engine),
        }
    }

    pub(crate) async fn query_schema(
        &self,
        tables: &[&str],
        indices: Option<&[&str]>,
    ) -> SqlResult<schema::SchemaSnapshot> {
        database_call!(self, |engine| conflict_stage(|| async {
            let table_names = Box::pin(engine.table_names()).await?;
            if !tables
                .iter()
                .all(|name| table_names.iter().any(|existing| existing == name))
            {
                return Ok(schema::SchemaSnapshot {
                    table_names,
                    ..schema::SchemaSnapshot::default()
                });
            }
            let (tables, indices, _) = Box::pin(engine.observe_schema(tables, indices)).await?;
            Ok(schema::SchemaSnapshot {
                table_names,
                tables,
                indices,
            })
        })
        .await)
    }

    pub(crate) async fn query_row_conflicts(
        &self,
        table: &str,
        key: &Row,
    ) -> SqlResult<Vec<String>> {
        database_call!(self, |engine| conflict_stage(
            || engine.row_conflicts(table, key)
        )
        .await)
    }

    pub(crate) async fn query_row_conflicts_batch(
        &self,
        table: &str,
        keys: &[Row],
    ) -> SqlResult<Vec<Vec<String>>> {
        database_call!(self, |engine| conflict_stage(
            || engine.row_conflicts_batch(table, keys)
        )
        .await)
    }

    pub(crate) async fn query_row_conflict_values(
        &self,
        table: &str,
        key: &Row,
    ) -> SqlResult<Vec<(String, Vec<Value>)>> {
        database_call!(self, |engine| conflict_stage(
            || engine.row_conflict_values(table, key)
        )
        .await)
    }

    pub(crate) async fn query_resolve_row(
        &self,
        table: &str,
        key: &Row,
        values: Vec<(String, Value)>,
    ) -> SqlResult<()> {
        database_call!(self, |engine| conflict_stage(
            || engine.resolve_row(table, key, values)
        )
        .await)
    }

    pub(crate) async fn query_execute_untimed(
        &self,
        statements: Vec<Statement>,
    ) -> SqlResult<Vec<QueryResult>> {
        if statements.is_empty() {
            return Err(QueryError::new(
                crate::ErrorKind::Validation,
                "statement batch must not be empty",
            ));
        }
        database_call!(self, |engine| engine.execute(statements).await)
    }

    pub(crate) async fn query_translate_and_execute_with_params<T>(
        &self,
        query: &str,
        params: Option<&QueryParams>,
        translator: &T,
    ) -> SqlResult<Vec<QueryResult>>
    where
        T: Translator + platform::MaybeSync,
    {
        database_call!(self, |engine| {
            engine
                .translate_and_execute_with_params(query, params, translator)
                .await
        })
    }

    pub(crate) async fn query_translate_and_execute<T>(
        &self,
        query: &str,
        translator: &T,
    ) -> SqlResult<Vec<QueryResult>>
    where
        T: Translator + platform::MaybeSync,
    {
        database_call!(self, |engine| engine
            .translate_and_execute(query, translator)
            .await)
    }

    pub(crate) async fn query_translate_and_select<T, U>(
        &self,
        query: &str,
        translator: &T,
    ) -> SqlResult<Vec<U>>
    where
        T: Translator + platform::MaybeSync,
        U: FromRow,
    {
        database_call!(self, |engine| engine
            .translate_and_select(query, translator)
            .await)
    }

    /// Serves SQL requests over TCP until shutdown.
    ///
    /// # Errors
    ///
    /// Returns an error if hosting or the server fails.
    #[cfg(feature = "server")]
    pub async fn serve_tcp(
        &self,
        address: SocketAddr,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), Box<dyn StdError + Send + Sync>> {
        self.serve_tcp_with_tls(address, None, shutdown).await
    }

    /// Serves SQL requests over TCP with optional TLS until shutdown.
    ///
    /// # Errors
    ///
    /// Returns an error if TLS configuration, hosting, or the server fails.
    #[cfg(feature = "server")]
    pub async fn serve_tcp_with_tls(
        &self,
        address: SocketAddr,
        identity: Option<(Vec<u8>, Vec<u8>)>,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), Box<dyn StdError + Send + Sync>> {
        self.serve_tcp_with_mtls(address, identity, None, shutdown)
            .await
    }

    /// Serves SQL requests over TCP with optional mutual TLS until shutdown.
    ///
    /// # Errors
    ///
    /// Returns an error if TLS configuration, hosting, or the server fails.
    #[cfg(feature = "server")]
    pub async fn serve_tcp_with_mtls(
        &self,
        address: SocketAddr,
        mut identity: Option<(Vec<u8>, Vec<u8>)>,
        client_ca: Option<Vec<u8>>,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), Box<dyn StdError + Send + Sync>> {
        match &self.backend {
            #[cfg(feature = "redb")]
            DatabaseBackend::File(engine) => {
                engine
                    .hosting(async {
                        let engine = engine.hosting_backend().await?;
                        let server =
                            crate::Server::tcp(address, EngineExecutor::new(engine.clone()));
                        drop(engine);
                        let server = match identity.take() {
                            Some((certificate, private_key)) => {
                                server.tls_identity(certificate, private_key)
                            }
                            None => server,
                        };
                        let server = match client_ca {
                            Some(ca) => server.tls_client_ca(ca),
                            None => server,
                        };
                        server.serve(shutdown).await
                    })
                    .await?
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                let server = crate::Server::tcp(address, EngineExecutor::new(engine.clone()));
                let server = match identity.take() {
                    Some((certificate, private_key)) => {
                        server.tls_identity(certificate, private_key)
                    }
                    None => server,
                };
                let server = match client_ca {
                    Some(ca) => server.tls_client_ca(ca),
                    None => server,
                };
                server.serve(shutdown).await
            }
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => {
                let server = crate::Server::tcp(address, EngineExecutor::new(engine.clone()));
                let server = match identity.take() {
                    Some((certificate, private_key)) => {
                        server.tls_identity(certificate, private_key)
                    }
                    None => server,
                };
                let server = match client_ca {
                    Some(ca) => server.tls_client_ca(ca),
                    None => server,
                };
                server.serve(shutdown).await
            }
        }
    }

    /// Returns the SQL service for a listener that hosts several stores.
    ///
    /// # Errors
    ///
    /// Returns an error if the database is retired.
    #[cfg(feature = "server")]
    pub async fn service_routes(&self) -> io::Result<crate::Routes> {
        Ok(match &self.backend {
            #[cfg(feature = "redb")]
            DatabaseBackend::File(engine) => {
                engine
                    .hosting(async {
                        let engine = engine.hosting_backend().await?.clone();
                        Ok::<_, io::Error>(
                            sql_server::QueryService::new(EngineExecutor::new(engine))
                                .into_routes(),
                        )
                    })
                    .await??
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                sql_server::QueryService::new(EngineExecutor::new(engine.clone())).into_routes()
            }
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => {
                sql_server::QueryService::new(EngineExecutor::new(engine.clone())).into_routes()
            }
        })
    }

    /// Serves SQL requests over a Unix socket until shutdown.
    ///
    /// # Errors
    ///
    /// Returns an error if hosting or the server fails.
    #[cfg(all(feature = "server", unix))]
    pub async fn serve_unix(
        &self,
        path: impl Into<PathBuf> + Send,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), Box<dyn StdError + Send + Sync>> {
        match &self.backend {
            #[cfg(feature = "redb")]
            DatabaseBackend::File(engine) => {
                engine
                    .hosting(async {
                        let engine = engine.hosting_backend().await?;
                        crate::Server::unix(path, EngineExecutor::new(engine.clone()))
                            .serve(shutdown)
                            .await
                    })
                    .await?
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                crate::Server::unix(path, EngineExecutor::new(engine.clone()))
                    .serve(shutdown)
                    .await
            }
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => {
                crate::Server::unix(path, EngineExecutor::new(engine.clone()))
                    .serve(shutdown)
                    .await
            }
        }
    }
}

#[cfg(feature = "sync")]
#[cfg(all(test, feature = "redb", feature = "sql"))]
mod tests {
    use super::*;
    use futures::executor::block_on;
    use std::{
        env, fs, process,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn conflict_query_futures_keep_engine_state_indirect() {
        let directory = tempfile::tempdir().expect("database directory");
        let database =
            Database::open(directory.path().join("conflicts.redb")).expect("conflict database");
        let key = Row::new(Vec::new());
        let keys = [key.clone()];
        let sizes = [
            size_of_val(&database.query_row_conflicts("security", &key)),
            size_of_val(&database.query_row_conflicts_batch("security", &keys)),
            size_of_val(&database.query_row_conflict_values("security", &key)),
            size_of_val(&database.query_resolve_row("security", &key, Vec::new())),
        ];
        assert!(
            sizes.iter().all(|size| *size < 4096),
            "conflict dispatch must not embed engine futures: {sizes:?}"
        );
    }

    #[cfg(feature = "in-memory")]
    #[test]
    fn embedded_handles_reject_empty_statement_batches() {
        block_on(async {
            let database = Database::in_memory();
            let error = database
                .client()
                .execute(Vec::new())
                .await
                .expect_err("empty statement batches are invalid");
            assert_eq!(error.kind, crate::ErrorKind::Validation);
        });
    }

    #[cfg(feature = "in-memory")]
    #[test]
    fn in_memory_database_uses_the_engine_api() {
        block_on(async {
            let database = Database::in_memory();
            let client = database.client();
            client
                .execute_sql("CREATE TABLE users (id UUID PRIMARY KEY, name TEXT)", None)
                .await
                .expect("execute SQL text");
            client
                .execute_sql("SELECT id FROM users", None)
                .await
                .expect("query created table");
        });
    }

    #[test]
    fn file_database_reopens_persisted_schema() {
        block_on(async {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let database_path =
                env::temp_dir().join(format!("ofdb-database-{}-{nanos}.redb", process::id()));

            {
                let database = Database::open(&database_path).unwrap();
                database
                    .client()
                    .translate_and_execute(
                        "CREATE TABLE users (id UUID PRIMARY KEY, name TEXT)",
                        &crate::SqlTranslator,
                    )
                    .await
                    .unwrap()
            };

            let database = Database::open(&database_path).unwrap();
            database
                .client()
                .translate_and_execute("SELECT id FROM users", &crate::SqlTranslator)
                .await
                .expect("query persisted schema");
            let _ = fs::remove_file(&database_path);
        });
    }
}

#[cfg(feature = "redb")]
#[allow(
    clippy::needless_pass_by_value,
    reason = "map_err supplies owned I/O errors"
)]
fn native_error(error: io::Error) -> QueryError {
    QueryError::new(crate::ErrorKind::Storage, error.to_string())
}

#[cfg(feature = "validated-history")]
#[path = "checked_history_session.rs"]
mod checked_history_session;
#[cfg(feature = "validated-history")]
/// Checked SQL history workflows over caller-owned transports.
#[derive(Clone, Copy, Debug)]
pub struct HistorySession<'a> {
    database: &'a Database,
    origin: engine::CommitOrigin,
}

#[cfg(feature = "validated-history")]
impl HistorySession<'_> {
    /// Marks rows received in this session as new to Storage. They count as local commits, so
    /// a Storage sync uploads them. Without this they are not sent back to their source.
    #[must_use]
    pub const fn for_direct_peer(mut self) -> Self {
        self.origin = engine::CommitOrigin::LocalClient;
        self
    }
}

#[cfg(feature = "validated-history")]
impl Database {
    /// Starts checked history workflows without configuring staging or publication storage.
    #[must_use]
    pub const fn history_session(&self) -> HistorySession<'_> {
        HistorySession {
            database: self,
            origin: engine::CommitOrigin::RemoteSync,
        }
    }
}

#[cfg(all(
    feature = "validated-history",
    any(
        feature = "in-memory",
        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
    )
))]
#[path = "browser_history_session.rs"]
mod browser_history_session;
#[cfg(all(
    feature = "validated-history",
    any(
        feature = "in-memory",
        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
    )
))]
#[path = "replica_checkpoint.rs"]
mod replica_checkpoint;
#[cfg(all(
    feature = "validated-history",
    any(
        feature = "in-memory",
        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
    )
))]
pub use browser_history_session::{
    HistoryReplicaChannel, HistoryReplicaPeer, ReplicaError, ReplicaIntent, ReplicaReceipt,
};

#[cfg(all(feature = "validated-history", feature = "redb"))]
#[path = "exclusive_history.rs"]
mod exclusive_history;
#[cfg(all(feature = "validated-history", feature = "redb"))]
pub use exclusive_history::ExclusiveHistory;

#[cfg(feature = "validated-history")]
#[path = "initial_restore.rs"]
mod initial_restore;

#[cfg(feature = "validated-history")]
#[path = "staged_history.rs"]
mod staged_history;
#[cfg(feature = "validated-history")]
pub use staged_history::{HistoryRecord, StagedHistory};

#[cfg(feature = "validated-history")]
#[path = "settle_conflicts.rs"]
mod settle_conflicts;
