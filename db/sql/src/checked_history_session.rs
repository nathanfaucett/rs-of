use core::fmt::Display;

#[cfg(not(target_arch = "wasm32"))]
use core::pin::Pin;
#[cfg(feature = "redb")]
use std::io;

#[cfg(feature = "redb")]
use engine::Kernel;
#[cfg(feature = "redb")]
use history::HistoryRevision;
use history::{RangeCursor, SessionConfig, SyncError, SyncResult, SyncRole, SyncTransport};

use super::{DatabaseBackend, HistorySession};

#[cfg(not(target_arch = "wasm32"))]
#[path = "history_session.rs"]
mod native;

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
    /// # Errors
    ///
    /// Returns an error for transport, protocol, staging, validation, or storage failure.
    pub async fn exchange_selected<T, Q, U>(
        self,
        transport: &mut T,
        config: &SessionConfig,
        role: SyncRole,
        selection: history::SyncSelection,
        check: Q,
    ) -> Result<SyncResult, SyncError<T::Error>>
    where
        T: SyncTransport + platform::MaybeSend,
        T::Error: Display + platform::MaybeSend,
        Q: FnMut() -> U + platform::MaybeSend,
        U: Future<Output = Result<(), String>> + platform::MaybeSend,
    {
        let memory = history::MemorySyncStageFactory::new(
            config.max_working_set_bytes.min(config.max_session_bytes),
        );
        match &self.database.backend {
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => {
                history::synchronize_selected_with_stage_factory_checked(
                    engine, transport, config, role, &memory, selection, check,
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
                    let factory = native_stage_factory(resource)
                        .map_err(|error| SyncError::Staging(error.to_string()))?;
                    history::synchronize_selected_with_stage_factory_checked(
                        &*engine, transport, config, role, &factory, selection, check,
                    )
                    .await
                }))
                .await
                .map_err(|error| SyncError::PreApply(error.to_string()))?,
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                history::synchronize_selected_with_stage_factory_checked(
                    engine, transport, config, role, &memory, selection, check,
                )
                .await
            }
        }
    }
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
        let memory = history::MemorySyncStageFactory::new(
            config.max_working_set_bytes.min(config.max_session_bytes),
        );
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
    /// Exchanges history using a resumable range cursor across bounded sessions.
    ///
    /// # Errors
    ///
    /// Returns an error for transport, validation, staging, or synchronization failure.
    pub async fn exchange_resumable<T, Q, U>(
        self,
        transport: &mut T,
        config: &SessionConfig,
        role: SyncRole,
        selection: history::SyncSelection,
        cursor: &mut RangeCursor,
        check: Q,
    ) -> Result<SyncResult, SyncError<T::Error>>
    where
        T: SyncTransport + platform::MaybeSend,
        T::Error: Display + platform::MaybeSend,
        Q: FnMut() -> U + platform::MaybeSend,
        U: Future<Output = Result<(), String>> + platform::MaybeSend,
    {
        let memory = history::MemorySyncStageFactory::new(
            config.max_working_set_bytes.min(config.max_session_bytes),
        );
        match &self.database.backend {
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => {
                history::synchronize_resumable_with_stage_factory_checked(
                    engine, transport, config, role, &memory, selection, cursor, check,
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
                    let factory = native_stage_factory(resource)
                        .map_err(|error| SyncError::Staging(error.to_string()))?;
                    history::synchronize_resumable_with_stage_factory_checked(
                        &*engine, transport, config, role, &factory, selection, cursor, check,
                    )
                    .await
                }))
                .await
                .map_err(|error| SyncError::PreApply(error.to_string()))?,
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                history::synchronize_resumable_with_stage_factory_checked(
                    engine, transport, config, role, &memory, selection, cursor, check,
                )
                .await
            }
        }
    }
    /// Serves one SQL v10 history snapshot from a pinned read transaction. Returns its
    /// revision and watermark. With the watermark of an earlier pull in `since`, only rows
    /// changed after it are compared, beside those the initiator selects.
    /// The caller must authorize admission and use a transport that checks every read and send.
    /// # Errors
    /// Returns an error for transport, protocol, storage, or native admission failure.
    #[cfg(feature = "redb")]
    pub async fn serve_pull<T>(
        self,
        transport: &mut T,
        config: &SessionConfig,
        since: Option<&str>,
    ) -> Result<(SyncResult, HistoryRevision, Option<String>), SyncError<T::Error>>
    where
        T: SyncTransport + platform::MaybeSend,
        T::Error: Display + platform::MaybeSend,
    {
        let DatabaseBackend::File(resource) = &self.database.backend else {
            return Err(engine::EngineError::Unsupported("native history serving").into());
        };
        resource
            .session(sync_stage(|| async {
                native_stage_factory(resource)
                    .map_err(|error| SyncError::Staging(error.to_string()))?;
                let engine = resource
                    .read()
                    .await
                    .map_err(|error| SyncError::PreApply(error.to_string()))?;
                // Read before the snapshot: a commit in between is compared again, never lost.
                let watermark = self
                    .database
                    .change_watermark()
                    .map_err(|error| SyncError::PreApply(error.to_string()))?;
                let selection = match since {
                    Some(since) => self
                        .database
                        .changes_since(since)
                        .await
                        .map_err(|error| SyncError::PreApply(error.to_string()))?,
                    None => None,
                };
                let tx = engine.kernel().read_transaction().await?;
                let revision =
                    Box::pin(history::history_revision_in_tx(engine.reconciler(), &tx)).await?;
                // The initiator holds the position. A session pauses at its byte budget.
                let mut cursor = RangeCursor::new("", "", "pull");
                let result = history::synchronize_pull_pinned(
                    &*engine,
                    &tx,
                    transport,
                    config,
                    selection,
                    Some(&mut cursor),
                )
                .await?;
                drop(tx);
                drop(engine);
                Ok((result, revision, watermark))
            }))
            .await
            .map_err(|error| SyncError::PreApply(error.to_string()))?
    }
    /// Serves one SQL v10 history snapshot using a resumable range cursor from a pinned read transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for transport, protocol, storage, or native admission failure.
    #[cfg(feature = "redb")]
    pub async fn serve_pull_resumable<T>(
        self,
        transport: &mut T,
        config: &SessionConfig,
        cursor: &mut RangeCursor,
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
                native_stage_factory(resource)
                    .map_err(|error| SyncError::Staging(error.to_string()))?;
                let engine = resource
                    .read()
                    .await
                    .map_err(|error| SyncError::PreApply(error.to_string()))?;
                let tx = engine.kernel().read_transaction().await?;
                let revision =
                    Box::pin(history::history_revision_in_tx(engine.reconciler(), &tx)).await?;
                let result = history::synchronize_pull_pinned(
                    &*engine,
                    &tx,
                    transport,
                    config,
                    None,
                    Some(cursor),
                )
                .await?;
                drop(tx);
                drop(engine);
                Ok((result, revision))
            }))
            .await
            .map_err(|error| SyncError::PreApply(error.to_string()))?
    }
}
