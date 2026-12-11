use core::convert::Infallible;
use core::fmt::Display;
use core::future::ready;

use engine::Engine;
use engine_automerge::AutomergeRowCodec;
use engine_redb::{NativeResource, RedbKernel};

use history::{
    HistoryPublication, HistoryRevision, MemorySyncStageFactory, ReplicaTagUpdate, SessionConfig,
    SyncError, SyncRole, SyncTransport,
};

use super::{Database, DatabaseBackend, conflict_stage, native_error};
use crate::{Error, Uuid, error::from_engine};

type NativeReplica = NativeResource<Engine<RedbKernel, AutomergeRowCodec>>;

impl Database {
    fn native_replica(&self) -> Result<&NativeReplica, Error> {
        let unsupported =
            || from_engine(engine::EngineError::Unsupported("dedicated native replica"));
        let DatabaseBackend::File(resource) = &self.backend else {
            return Err(unsupported());
        };
        resource
            .dedicated_stage_directory()
            .map_err(native_error)?
            .ok_or_else(unsupported)?;
        Ok(resource)
    }

    /// Checks that this database has an available dedicated native replica location.
    ///
    /// # Errors
    /// Rejects other backends and unavailable or retired files.
    pub fn check_native_replica(&self) -> Result<(), Error> {
        self.native_replica().map(|_| ())
    }

    /// Captures a bounded, detached snapshot and its exact history revision in one read.
    ///
    /// # Errors
    /// Returns an error for failed admission, snapshot, or materialization.
    pub async fn pin_native_replica(&self) -> Result<(Self, HistoryRevision), Error> {
        let resource = self.native_replica()?;
        let units = {
            let engine = resource.read().await.map_err(native_error)?;
            conflict_stage(|| {
                history::export_sync_state_bounded_for(&*engine, history::DEFAULT_MAX_SESSION_BYTES)
            })
            .await
            .map_err(from_engine)?
        };
        let revision = history::history_revision(&units);
        let snapshot = Self::in_memory();
        snapshot.import_history(units).await?;
        Ok((snapshot, revision))
    }

    /// Transfers a detached in-memory snapshot using SQL's one-way pull protocol.
    /// The responder only serves history and the initiator only receives it.
    ///
    /// # Errors
    /// Returns an error for a non-memory stage or failed transfer.
    pub async fn transfer_replica_snapshot<T: SyncTransport + Send>(
        &self,
        transport: &mut T,
        config: &SessionConfig,
        role: SyncRole,
    ) -> Result<(), SyncError<T::Error>>
    where
        T::Error: Display + Send,
    {
        let DatabaseBackend::InMemory(engine) = &self.backend else {
            return Err(engine::EngineError::Unsupported("detached snapshot").into());
        };
        let factory = MemorySyncStageFactory::new(config.max_session_bytes);
        conflict_stage(|| {
            history::synchronize_pull_with_stage_factory(engine, transport, config, role, &factory)
        })
        .await
        .map(|_| ())
    }

    /// Reads the local-only replica tag from a dedicated native database.
    ///
    /// # Errors
    /// Returns an error on failed admission or storage read.
    pub async fn native_replica_tag(&self) -> Result<Option<Vec<u8>>, Error> {
        let resource = self.native_replica()?;
        let engine = resource.read().await.map_err(native_error)?;
        conflict_stage(|| history::initial_restore_tag_for(&*engine))
            .await
            .map_err(from_engine)
    }

    /// Replaces the replica tag if it still matches, under the dedicated writer admission.
    ///
    /// # Errors
    /// Returns an error on failed admission, guard or storage failure.
    pub async fn replace_native_replica_tag(
        &self,
        expected: Option<Vec<u8>>,
        tag: Vec<u8>,
        check: impl Fn() -> Result<(), String> + Send + Sync,
    ) -> Result<bool, Error> {
        let resource = self.native_replica()?;
        let engine = resource.read().await.map_err(native_error)?;
        conflict_stage(|| {
            history::replace_initial_restore_tag_checked_for(&*engine, expected, tag, move || {
                self.check_native_replica()
                    .map_err(|error| error.to_string())?;
                check()
            })
        })
        .await
        .map_err(from_engine)
    }

    /// Publishes an exact candidate and compare-replaces the Chain journal in the same commit.
    /// # Errors
    /// Rejects unsupported backends, stale history or journal, denied guards and failed commits.
    pub async fn publish_tagged_native_replica(
        &self,
        staged: &Self,
        revisions: (HistoryRevision, HistoryRevision),
        previous: Option<Vec<u8>>,
        next: Vec<u8>,
        check: impl FnOnce() -> Result<(), String> + Send,
    ) -> Result<(), SyncError<Infallible>> {
        let resource = self
            .native_replica()
            .map_err(|error| SyncError::PreApply(error.to_string()))?;
        let DatabaseBackend::InMemory(stage) = &staged.backend else {
            return Err(engine::EngineError::Unsupported("detached snapshot").into());
        };
        resource
            .session(conflict_stage(|| async {
                let engine = resource
                    .read()
                    .await
                    .map_err(|error| SyncError::PreApply(error.to_string()))?;
                history::publish_tagged_history_for(
                    &*engine,
                    stage,
                    history::DEFAULT_MAX_SESSION_BYTES,
                    revisions,
                    ReplicaTagUpdate {
                        key: Vec::new(),
                        expected: previous,
                        next,
                    },
                    || {
                        self.check_native_replica()
                            .map_err(|error| error.to_string())?;
                        check()
                    },
                )
                .await
            }))
            .await
            .map_err(|error| SyncError::PreApply(error.to_string()))?
    }

    /// Compare-publishes an exact detached candidate under the dedicated writer. If an operation
    /// is supplied, the transaction also records its receipt for check and recovery.
    ///
    /// # Errors
    /// Returns an error for a changed destination, invalid candidate, reused operation, denied
    /// guard, or failed storage or admission.
    pub async fn publish_native_replica(
        &self,
        staged: &Self,
        expected: HistoryRevision,
        candidate: HistoryRevision,
        operation: Option<Uuid>,
        check: impl FnOnce() -> Result<(), String> + Send,
    ) -> Result<(), SyncError<Infallible>> {
        let resource = self
            .native_replica()
            .map_err(|error| SyncError::PreApply(error.to_string()))?;
        let DatabaseBackend::InMemory(stage) = &staged.backend else {
            return Err(engine::EngineError::Unsupported("detached snapshot").into());
        };
        resource
            .session(conflict_stage(|| async {
                let engine = resource
                    .read()
                    .await
                    .map_err(|error| SyncError::PreApply(error.to_string()))?;
                let guard = || {
                    self.check_native_replica()
                        .map_err(|error| error.to_string())?;
                    check()
                };
                let max = history::DEFAULT_MAX_SESSION_BYTES;
                if let Some(operation) = operation {
                    let publication = HistoryPublication {
                        operation,
                        expected,
                        candidate,
                    };
                    conflict_stage(|| {
                        history::compare_publish_history_for(
                            &*engine,
                            stage,
                            max,
                            publication,
                            || ready(guard()),
                        )
                    })
                    .await
                } else {
                    conflict_stage(|| {
                        history::publish_local_history_for(
                            &*engine, stage, max, expected, candidate, None, guard,
                        )
                    })
                    .await
                }
            }))
            .await
            .map_err(|error| SyncError::PreApply(error.to_string()))?
    }
}
