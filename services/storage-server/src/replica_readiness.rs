use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use file_system::{FileSystemId, FileSystemReadiness};
use of_model::{
    id::Id,
    server::storage::selection::ReplicaReadiness,
    storage::{namespace::StorageNamespace, resource_catalog::ResourceKind},
};

use crate::router::resources::ResourceState;

type ExchangeKey = (String, Id, ResourceKind, Id);

#[derive(Clone, Default)]
pub struct ExchangeTracker(Arc<Mutex<BTreeMap<ExchangeKey, String>>>);

impl ExchangeTracker {
    pub fn record(
        &self,
        owner_subject: &str,
        application_id: Id,
        kind: ResourceKind,
        resource_id: Id,
        watermark: String,
    ) {
        self.0
            .lock()
            .expect("exchange tracker lock poisoned")
            .insert(
                (owner_subject.to_owned(), application_id, kind, resource_id),
                watermark,
            );
    }

    pub fn is_verified(
        &self,
        owner_subject: &str,
        application_id: Id,
        kind: ResourceKind,
        resource_id: Id,
        current_watermark: &str,
    ) -> bool {
        self.0
            .lock()
            .expect("exchange tracker lock poisoned")
            .get(&(owner_subject.to_owned(), application_id, kind, resource_id))
            .is_some_and(|recorded| recorded == current_watermark)
    }

    pub fn clear(
        &self,
        owner_subject: &str,
        application_id: Id,
        kind: ResourceKind,
        resource_id: Id,
    ) {
        self.0.lock().expect("exchange tracker lock poisoned").remove(&(
            owner_subject.to_owned(),
            application_id,
            kind,
            resource_id,
        ));
    }
}

pub(crate) async fn inspect_local(
    state: &ResourceState,
    scope: &(impl StorageNamespace + Sync),
    kind: ResourceKind,
    resource_id: Id,
) -> ReplicaReadiness {
    match kind {
        ResourceKind::Sql | ResourceKind::Kv => ReplicaReadiness::Pending,
        ResourceKind::FileSystem => {
            let Ok(fs_id) = FileSystemId::parse(&resource_id.to_string()) else {
                return ReplicaReadiness::Pending;
            };
            let Some(file_systems) = state.file_systems.as_ref() else {
                return ReplicaReadiness::Pending;
            };
            match file_systems.open_existing_resource(scope, fs_id).await {
                Ok(None) | Err(_) => ReplicaReadiness::Pending,
                Ok(Some(fs)) => {
                    let verified = fs.metadata_watermark().await.ok().is_some_and(|watermark| {
                        state.readiness.is_verified(
                            scope.user_sub(),
                            scope.application_id(),
                            ResourceKind::FileSystem,
                            resource_id,
                            &watermark,
                        )
                    });
                    match fs.inspect_offline_readiness().await {
                        Err(_) | Ok(FileSystemReadiness::Incomplete) => {
                            ReplicaReadiness::Incomplete
                        }
                        Ok(FileSystemReadiness::Passthrough) => ReplicaReadiness::ProviderRequired,
                        Ok(FileSystemReadiness::Empty) => {
                            if verified {
                                ReplicaReadiness::Synchronized
                            } else {
                                ReplicaReadiness::Pending
                            }
                        }
                        Ok(FileSystemReadiness::AvailableOffline) => {
                            if verified {
                                ReplicaReadiness::Synchronized
                            } else {
                                ReplicaReadiness::Local
                            }
                        }
                    }
                }
            }
        }
    }
}
