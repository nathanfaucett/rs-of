use core::fmt::Display;

#[cfg(not(target_arch = "wasm32"))]
use core::pin::Pin;
#[cfg(feature = "redb")]
use std::io;

#[cfg(feature = "redb")]
use history::HistoryRevision;
use history::{SessionConfig, SyncError, SyncResult, SyncRole, SyncTransport};

use super::{Database, DatabaseBackend};

#[cfg(not(target_arch = "wasm32"))]
#[path = "history_session.rs"]
mod native;

/// Checked SQL history workflows over caller-owned transports.
#[derive(Debug)]
pub struct HistorySession<'a> {
    database: &'a Database,
}

impl Database {
    /// Accesses history exchange and delivery without configuring staging.
    #[must_use]
    pub const fn history_session(&self) -> HistorySession<'_> {
        HistorySession { database: self }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[inline(never)]
fn sync_stage<F: Future>(make: impl FnOnce() -> F) -> Pin<Box<F>> {
    Box::pin(make())
}

#[cfg(feature = "redb")]
fn replica_stage_factory<R: Clone + Send + Sync + 'static>(
    resource: &engine_redb::NativeResource<R>,
) -> io::Result<Option<history::FileSyncStageFactory>> {
    let Some(directory) = resource.dedicated_stage_directory()? else {
        return Ok(None);
    };
    let owner = resource.clone();
    let factory = history::FileSyncStageFactory::beside_replica(directory, move || {
        owner.dedicated_stage_directory().map(|_| ())
    });
    Ok(Some(factory))
}

#[cfg(feature = "redb")]
fn native_stage_factory<R: Clone + Send + Sync + 'static>(
    resource: &engine_redb::NativeResource<R>,
) -> io::Result<history::NativeSyncStageFactory> {
    if let Some(namespace) = resource.shared_namespace() {
        return Ok(history::NativeSyncStageFactory::shared(namespace));
    }
    replica_stage_factory(resource)?
        .map(Into::into)
        .ok_or_else(|| io::Error::other("missing dedicated Replica location"))
}

impl HistorySession<'_> {
    /// Exchanges history for one resource with admission checks. Dedicated Replicas
    /// stage records beside their database files. Other backends stage in bounded memory.
    /// The caller authorizes admission and supplies a check before each apply batch.
    /// On WASM the check also runs before issuing the commit. Issued commits can finish.
    /// Earlier complete batches can remain committed if the session fails.
    ///
    /// # Errors
    ///
    /// Returns an error for transport, validation, staging, or synchronization failure.
    pub async fn exchange<T, Q, U>(
        self,
        transport: &mut T,
        config: &SessionConfig,
        role: SyncRole,
        check: Q,
    ) -> Result<SyncResult, SyncError<T::Error>>
    where
        T: SyncTransport + platform::MaybeSend,
        T::Error: Display + platform::MaybeSend,
        Q: FnMut() -> U + platform::MaybeSend,
        U: Future<Output = Result<(), String>> + platform::MaybeSend,
    {
        let memory = history::MemorySyncStageFactory::new(config.max_session_bytes);
        match &self.database.backend {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                history::synchronize_with_stage_factory_checked(
                    engine, transport, config, role, &memory, check,
                )
                .await
            }
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => {
                history::synchronize_with_stage_factory_checked(
                    engine, transport, config, role, &memory, check,
                )
                .await
            }
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => resource
                .session(sync_stage(|| async {
                    let engine = resource
                        .read()
                        .await
                        .map_err(|error| SyncError::PreApply(error.to_string()))?;
                    let Some(factory) = replica_stage_factory(resource)
                        .map_err(|error| SyncError::Staging(error.to_string()))?
                    else {
                        return sync_stage(|| {
                            history::synchronize_with_stage_factory_checked(
                                &*engine, transport, config, role, &memory, check,
                            )
                        })
                        .await;
                    };
                    history::synchronize_with_stage_factory_checked(
                        &*engine, transport, config, role, &factory, check,
                    )
                    .await
                }))
                .await
                .map_err(|error| SyncError::PreApply(error.to_string()))?,
        }
    }
    /// Serves one SQL v7 history snapshot and returns the revision of the history delivered.
    /// The caller must authorize admission and use a transport that checks every read and send.
    /// # Errors
    /// Returns an error for transport, protocol, storage, or native admission failure.
    #[cfg(feature = "redb")]
    pub async fn serve_pull<T>(
        self,
        transport: &mut T,
        config: &SessionConfig,
    ) -> Result<(SyncResult, HistoryRevision), SyncError<T::Error>>
    where
        T: SyncTransport + platform::MaybeSend,
        T::Error: Display + platform::MaybeSend,
    {
        let DatabaseBackend::File(resource) = &self.database.backend else {
            return Err(engine::EngineError::Unsupported("native history serving").into());
        };
        resource
            .session(sync_stage(|| async {
                let factory = native_stage_factory(resource)
                    .map_err(|error| SyncError::Staging(error.to_string()))?;
                let engine = resource
                    .read()
                    .await
                    .map_err(|error| SyncError::PreApply(error.to_string()))?;
                let units = sync_stage(|| {
                    history::export_sync_state_bounded_for(&*engine, config.max_session_bytes)
                })
                .await?;
                drop(engine);
                let revision = history::history_revision(&units);
                let snapshot = engine::Engine::new(
                    engine::InMemoryKernel::new(),
                    engine_automerge::AutomergeRowCodec::new(),
                );
                sync_stage(|| history::apply_sync_state_batch_for(&snapshot, units)).await?;
                let result = history::synchronize_pull_with_stage_factory(
                    &snapshot,
                    transport,
                    config,
                    SyncRole::Responder,
                    &factory,
                )
                .await?;
                Ok((result, revision))
            }))
            .await
            .map_err(|error| SyncError::PreApply(error.to_string()))?
    }
}
