use core::convert::Infallible;
use core::fmt::Display;

use history::{
    HistoryPublication, MemorySyncStageFactory, SessionConfig, SyncError, SyncRole, SyncTransport,
};

use super::{Database, DatabaseBackend};
use crate::{Error, error::from_engine};

const JOURNAL: &[u8] = b"of-chain/sql-replica-journal\x01";

impl Database {
    /// Checks that this replica uses persistent browser storage.
    /// # Errors
    /// Rejects non-IndexedDB databases.
    pub fn check_browser_replica(&self) -> Result<(), Error> {
        match self.backend {
            DatabaseBackend::IndexedDb(_) => Ok(()),
            _ => Err(from_engine(engine::EngineError::Unsupported(
                "IndexedDB replica",
            ))),
        }
    }

    /// Reads the browser Chain journal, separate from the Storage journal.
    /// # Errors
    /// Rejects unsupported backends and failed reads.
    pub async fn browser_replica_tag(&self) -> Result<Option<Vec<u8>>, Error> {
        let DatabaseBackend::IndexedDb(engine) = &self.backend else {
            return Err(from_engine(engine::EngineError::Unsupported(
                "IndexedDB replica",
            )));
        };
        history::replica_tag_for(engine, JOURNAL)
            .await
            .map_err(from_engine)
    }

    /// Compare-writes the browser Chain journal under the caller guard.
    /// # Errors
    /// Rejects unsupported backends, denied guards, and failed writes.
    pub async fn replace_browser_replica_tag(
        &self,
        expected: Option<Vec<u8>>,
        tag: Vec<u8>,
        check: impl Fn() -> Result<(), String>,
    ) -> Result<bool, Error> {
        let DatabaseBackend::IndexedDb(engine) = &self.backend else {
            return Err(from_engine(engine::EngineError::Unsupported(
                "IndexedDB replica",
            )));
        };
        history::replace_replica_tag_checked_for(engine, JOURNAL.to_vec(), expected, tag, check)
            .await
            .map_err(from_engine)
    }

    /// Transfers a detached snapshot without writing to the serving database.
    /// # Errors
    /// Rejects unsupported backends and failed transfers.
    pub async fn transfer_replica_snapshot<T: SyncTransport>(
        &self,
        transport: &mut T,
        config: &SessionConfig,
        role: SyncRole,
    ) -> Result<(), SyncError<T::Error>>
    where
        T::Error: Display,
    {
        let DatabaseBackend::InMemory(engine) = &self.backend else {
            return Err(engine::EngineError::Unsupported("detached snapshot").into());
        };
        let factory = MemorySyncStageFactory::new(config.max_session_bytes);
        history::synchronize_pull_with_stage_factory(engine, transport, config, role, &factory)
            .await
            .map(|_| ())
    }

    /// Publishes the exact candidate and records its receipt in one guarded transaction.
    /// # Errors
    /// Rejects unsupported backends, stale revisions, reused operations, and failed commits.
    pub async fn compare_publish_browser_replica(
        &self,
        staged: &Self,
        publication: HistoryPublication,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), SyncError<Infallible>> {
        let (DatabaseBackend::IndexedDb(engine), DatabaseBackend::InMemory(stage)) =
            (&self.backend, &staged.backend)
        else {
            return Err(engine::EngineError::Unsupported(
                "IndexedDB replica with detached snapshot",
            )
            .into());
        };
        history::compare_publish_optimistic_for(
            engine,
            stage,
            history::DEFAULT_MAX_SESSION_BYTES,
            publication,
            check,
        )
        .await
    }

    /// Resolves the real transaction receipt or records a terminal cancellation.
    /// # Errors
    /// Rejects unsupported backends, conflicting operations, and failed commits.
    pub async fn resolve_browser_publication(
        &self,
        publication: HistoryPublication,
        check: impl FnOnce() -> Result<(), String>,
    ) -> Result<bool, SyncError<Infallible>> {
        let DatabaseBackend::IndexedDb(engine) = &self.backend else {
            return Err(engine::EngineError::Unsupported("IndexedDB replica").into());
        };
        history::resolve_optimistic_publication_for(engine, publication, check).await
    }
}
