#[cfg(feature = "redb")]
use core::convert::Infallible;
use core::fmt::Display;

#[cfg(not(feature = "std"))]
use alloc::{
    boxed::Box,
    string::{String, ToString},
    vec::Vec,
};

#[cfg(feature = "redb")]
use super::native_stage_factory;
use super::sync_stage;
use super::{Database, DatabaseBackend};
#[cfg(feature = "redb")]
use crate::database::native_error;
use crate::error::from_engine;
#[allow(unused_imports, reason = "used in test module")]
use history::{HistoryPublication, SessionConfig, SyncError, SyncResult, SyncRole, SyncTransport};
#[allow(unused_imports, reason = "used in test module")]
use std::io;
use value::Value;

impl Database {
    /// Returns the synchronization manifest for this database.
    ///
    /// # Errors
    ///
    /// Returns an error if native admission or manifest construction fails.
    pub async fn history_manifest(&self) -> Result<history::SyncManifest, crate::Error> {
        match &self.backend {
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => {
                let guard = resource.read().await.map_err(native_error)?;
                let engine = &*guard;
                let result = Box::pin(history::sync_manifest_for(engine))
                    .await
                    .map_err(from_engine);
                drop(guard);
                result
            }
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => Box::pin(history::sync_manifest_for(engine))
                .await
                .map_err(from_engine),
        }
    }
    /// Exports all synchronization state.
    ///
    /// # Errors
    ///
    /// Returns an error if native admission or state export fails.
    pub async fn export_history(&self) -> Result<Vec<history::SyncStateUnit>, crate::Error> {
        match &self.backend {
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => {
                let guard = resource.read().await.map_err(native_error)?;
                let engine = &*guard;
                let result = history::export_sync_state_for(engine)
                    .await
                    .map_err(from_engine);
                drop(guard);
                result
            }
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => history::export_sync_state_for(engine)
                .await
                .map_err(from_engine),
        }
    }
    /// Trusted native restore. The caller must authorize the payload; network owners must use checked exchange.
    ///
    /// # Errors
    ///
    /// Returns an error if native admission or state application fails.
    pub async fn apply_history(&self, unit: history::SyncStateUnit) -> Result<(), crate::Error> {
        match &self.backend {
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => {
                let guard = resource.read().await.map_err(native_error)?;
                let engine = &*guard;
                let result = Box::pin(history::apply_sync_state_for(engine, unit))
                    .await
                    .map_err(from_engine);
                drop(guard);
                result
            }
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => {
                Box::pin(history::apply_sync_state_for(engine, unit))
                    .await
                    .map_err(from_engine)
            }
        }
    }
    /// Imports trusted catalog and row history in separate validated batches.
    /// A later batch can fail after an earlier batch commits. Use a private stage if
    /// a failure must leave the destination unchanged. This is not peer admission.
    ///
    /// # Errors
    ///
    /// Returns an error if native admission or batch state application fails.
    pub async fn import_history(
        &self,
        units: Vec<history::SyncStateUnit>,
    ) -> Result<(), crate::Error> {
        match &self.backend {
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => {
                let guard = resource.read().await.map_err(native_error)?;
                let engine = &*guard;
                let result = Box::pin(history::apply_sync_state_batch_for(engine, units))
                    .await
                    .map_err(from_engine);
                drop(guard);
                result
            }
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => {
                Box::pin(history::apply_sync_state_batch_for(engine, units))
                    .await
                    .map_err(from_engine)
            }
        }
    }
    /// Checks first-upload eligibility. This is only a preflight; publish checks again atomically.
    ///
    /// # Errors
    ///
    /// Returns an error if native admission or the catalog read fails.
    #[cfg(feature = "redb")]
    pub async fn first_upload_is_eligible(&self) -> Result<bool, crate::Error> {
        let DatabaseBackend::File(resource) = &self.backend else {
            return Err(from_engine(engine::EngineError::Unsupported(
                "native first upload",
            )));
        };
        let engine = resource.read().await.map_err(native_error)?;
        sync_stage(|| history::catalog_history_is_empty_for(&*engine))
            .await
            .map_err(from_engine)
    }

    /// Receives SQL v7 into a private staging database and publishes it only into a previously
    /// unused native destination. A caller must report success separately from SQL v7 completion.
    /// The final check runs under the actual writer. It must be bounded and read-only on that host.
    ///
    /// # Errors
    ///
    /// Returns an error for transport, validation, authorization, staging, or publish failure.
    #[cfg(feature = "redb")]
    pub async fn receive_first_upload<T, Q, U, P, V>(
        &self,
        transport: &mut T,
        config: &SessionConfig,
        check: Q,
        publish: P,
    ) -> Result<(), SyncError<T::Error>>
    where
        T: SyncTransport + platform::MaybeSend,
        T::Error: Display + platform::MaybeSend,
        Q: FnMut() -> U + platform::MaybeSend,
        U: Future<Output = Result<(), String>> + platform::MaybeSend,
        P: FnOnce() -> V + platform::MaybeSend,
        V: Future<Output = Result<(), String>> + platform::MaybeSend,
    {
        self.receive_private_publication(transport, config, check, publish, None)
            .await
    }

    /// Checks for an exact durable receipt without a write or an owner exchange.
    /// # Errors
    /// Returns an error on storage failure or reuse with different revisions.
    #[cfg(feature = "redb")]
    pub async fn check_history_publication(
        &self,
        publication: HistoryPublication,
    ) -> Result<bool, SyncError<Infallible>> {
        let DatabaseBackend::File(resource) = &self.backend else {
            return Err(engine::EngineError::Unsupported("native history publication").into());
        };
        resource
            .session(sync_stage(|| async {
                let engine = resource
                    .read()
                    .await
                    .map_err(|error| SyncError::PreApply(error.to_string()))?;
                history::check_history_publication_for(&*engine, publication).await
            }))
            .await
            .map_err(|error| SyncError::PreApply(error.to_string()))?
    }

    /// Resolves the exact publication without sending history. A false result permanently
    /// prevents this operation from publishing on this database.
    /// # Errors
    /// Returns an error for storage failure, conflicting use, or failed authorization.
    #[cfg(feature = "redb")]
    pub async fn resolve_history_publication<Q, U>(
        &self,
        publication: HistoryPublication,
        check: Q,
    ) -> Result<bool, SyncError<Infallible>>
    where
        Q: FnOnce() -> U + platform::MaybeSend,
        U: Future<Output = Result<(), String>> + platform::MaybeSend,
    {
        let DatabaseBackend::File(resource) = &self.backend else {
            return Err(engine::EngineError::Unsupported("native history publication").into());
        };
        resource
            .session(sync_stage(|| async {
                let engine = resource
                    .read()
                    .await
                    .map_err(|error| SyncError::PreApply(error.to_string()))?;
                history::resolve_history_publication_for(&*engine, publication, check).await
            }))
            .await
            .map_err(|error| SyncError::PreApply(error.to_string()))?
    }

    /// Receives a complete candidate into a private stage and compares, publishes and records
    /// its receipt in the same guarded native transaction as first upload.
    /// # Errors
    /// Returns an error for stale revisions, duplicate operations or failed exchange or publish.
    #[cfg(feature = "redb")]
    pub async fn receive_history_publication<T, Q, U, P, V>(
        &self,
        transport: &mut T,
        config: &SessionConfig,
        publication: HistoryPublication,
        check: Q,
        publish: P,
    ) -> Result<(), SyncError<T::Error>>
    where
        T: SyncTransport + platform::MaybeSend,
        T::Error: Display + platform::MaybeSend,
        Q: FnMut() -> U + platform::MaybeSend,
        U: Future<Output = Result<(), String>> + platform::MaybeSend,
        P: FnOnce() -> V + platform::MaybeSend,
        V: Future<Output = Result<(), String>> + platform::MaybeSend,
    {
        self.receive_private_publication(transport, config, check, publish, Some(publication))
            .await
    }

    #[cfg(feature = "redb")]
    async fn receive_private_publication<T, Q, U, P, V>(
        &self,
        transport: &mut T,
        config: &SessionConfig,
        mut check: Q,
        publish: P,
        publication: Option<HistoryPublication>,
    ) -> Result<(), SyncError<T::Error>>
    where
        T: SyncTransport + platform::MaybeSend,
        T::Error: Display + platform::MaybeSend,
        Q: FnMut() -> U + platform::MaybeSend,
        U: Future<Output = Result<(), String>> + platform::MaybeSend,
        P: FnOnce() -> V + platform::MaybeSend,
        V: Future<Output = Result<(), String>> + platform::MaybeSend,
    {
        let DatabaseBackend::File(resource) = &self.backend else {
            return Err(engine::EngineError::Unsupported("native first upload").into());
        };
        resource
            .session(sync_stage(|| async {
                let factory = native_stage_factory(resource)
                    .map_err(|error| SyncError::Staging(error.to_string()))?;
                let staged = engine::Engine::new(
                    engine::InMemoryKernel::new(),
                    engine_automerge::AutomergeRowCodec::new(),
                );
                sync_stage(|| {
                    history::synchronize_with_stage_factory_checked(
                        &staged,
                        transport,
                        config,
                        SyncRole::Responder,
                        &factory,
                        &mut check,
                    )
                })
                .await?;
                check().await.map_err(SyncError::PreApply)?;
                let engine = resource
                    .read()
                    .await
                    .map_err(|error| SyncError::PreApply(error.to_string()))?;
                let publish = || async {
                    publish().await?;
                    resource
                        .dedicated_stage_directory()
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                };
                if let Some(publication) = publication {
                    sync_stage(|| {
                        history::compare_publish_history_for(
                            &*engine,
                            &staged,
                            config.max_session_bytes,
                            publication,
                            publish,
                        )
                    })
                    .await
                } else {
                    sync_stage(|| {
                        history::publish_initial_history_for(
                            &*engine,
                            &staged,
                            config.max_session_bytes,
                            publish,
                        )
                    })
                    .await
                }
            }))
            .await
            .map_err(|error| SyncError::PreApply(error.to_string()))?
    }

    /// Exchanges validated table history with admission checks.
    ///
    /// # Errors
    ///
    /// Returns an error for transport, validation, staging, or synchronization failure.
    pub async fn exchange_history<T, V, C, Q, U>(
        &self,
        transport: &mut T,
        config: &SessionConfig,
        role: SyncRole,
        tables: &[&str],
        validate: V,
        validate_candidate: C,
        check: Q,
    ) -> Result<SyncResult, SyncError<T::Error>>
    where
        T: SyncTransport + platform::MaybeSend,
        T::Error: Display + platform::MaybeSend,
        V: Fn(&str, &str, &Value) -> Result<(), String> + platform::MaybeSend + platform::MaybeSync,
        C: Fn(&history::SyncCandidateView) -> Result<(), String> + Send + Sync,
        Q: FnMut() -> U + platform::MaybeSend,
        U: Future<Output = Result<(), String>> + platform::MaybeSend,
    {
        let memory = history::MemorySyncStageFactory::new(config.max_session_bytes);
        match &self.backend {
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => resource
                .session(sync_stage(|| async {
                    let factory = native_stage_factory(resource)
                        .map_err(|error| SyncError::Staging(error.to_string()))?;
                    let engine = resource
                        .read()
                        .await
                        .map_err(|error| SyncError::PreApply(error.to_string()))?;

                    sync_stage(|| {
                        history::synchronize_tables_with_stage_factory_candidate_validated_checked(
                            &*engine,
                            transport,
                            config,
                            role,
                            &factory,
                            tables,
                            validate,
                            &validate_candidate,
                            check,
                        )
                    })
                    .await
                }))
                .await
                .map_err(|error| SyncError::PreApply(error.to_string()))?,
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                sync_stage(|| {
                    history::synchronize_tables_with_stage_factory_candidate_validated_checked(
                        engine,
                        transport,
                        config,
                        role,
                        &memory,
                        tables,
                        validate,
                        &validate_candidate,
                        check,
                    )
                })
                .await
            }
            #[cfg(feature = "in-memory")]
            DatabaseBackend::InMemory(engine) => {
                sync_stage(|| {
                    history::synchronize_tables_with_stage_factory_candidate_validated_checked(
                        engine,
                        transport,
                        config,
                        role,
                        &memory,
                        tables,
                        validate,
                        &validate_candidate,
                        check,
                    )
                })
                .await
            }
        }
    }
}
