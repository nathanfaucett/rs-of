use core::convert::Infallible;
use core::fmt::Display;

use history::{
    HistoryRevision, MemorySyncStageFactory, ReplicaTagUpdate, SessionConfig, SyncError, SyncRole,
    SyncTransport,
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

    /// Marks a pristine local database, or claims it for one sync scope without changing history.
    /// An empty scope marks local provenance and cannot replace an existing binding.
    /// # Errors
    /// Rejects non-IndexedDB databases and failed storage operations.
    pub async fn bind_browser_sync_scope(&self, scope: Vec<u8>) -> Result<bool, Error> {
        const KEY: &[u8] = b"of/sql/application-sync-scope";
        let DatabaseBackend::IndexedDb(engine) = &self.backend else {
            return Err(from_engine(engine::EngineError::Unsupported(
                "IndexedDB replica",
            )));
        };
        loop {
            let previous = history::replica_tag_for(engine, KEY)
                .await
                .map_err(from_engine)?;
            if let Some(bound) = &previous {
                if scope.is_empty() || *bound == scope {
                    return Ok(true);
                }
                if !bound.is_empty() {
                    return Ok(false);
                }
            } else if !self.initial_restore_is_eligible().await? {
                return Ok(false);
            }
            if history::replace_replica_tag_checked_for(
                engine,
                KEY.to_vec(),
                previous,
                scope.clone(),
                || Ok(()),
            )
            .await
            .map_err(from_engine)?
            {
                return Ok(true);
            }
        }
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

    /// Publishes an exact candidate and compare-replaces the Chain journal in the same commit.
    /// # Errors
    /// Rejects unsupported backends, stale history or journal, denied guards and failed commits.
    pub async fn publish_tagged_browser_replica(
        &self,
        staged: &Self,
        revisions: (HistoryRevision, HistoryRevision),
        previous: Option<Vec<u8>>,
        next: Vec<u8>,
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
        history::publish_tagged_history_for(
            engine,
            stage,
            history::DEFAULT_MAX_SESSION_BYTES,
            revisions,
            ReplicaTagUpdate {
                key: JOURNAL.to_vec(),
                expected: previous,
                next,
            },
            check,
        )
        .await
    }
}
