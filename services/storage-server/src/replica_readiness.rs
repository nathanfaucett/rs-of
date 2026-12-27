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

type TrackerKey = (String, Id, ResourceKind, Id);

#[derive(Clone, Default)]
pub(crate) struct ExchangeTracker(Arc<Mutex<BTreeMap<TrackerKey, String>>>);

impl ExchangeTracker {
    pub(crate) fn record(
        &self,
        owner_subject: &str,
        application_id: Id,
        kind: ResourceKind,
        resource_id: Id,
        watermark: String,
    ) {
        self.0
            .lock()
            .expect("exchange tracker lock is unpoisoned")
            .insert(
                (owner_subject.to_owned(), application_id, kind, resource_id),
                watermark,
            );
    }

    pub(crate) fn is_verified(
        &self,
        owner_subject: &str,
        application_id: Id,
        kind: ResourceKind,
        resource_id: Id,
        current_watermark: &str,
    ) -> bool {
        self.0
            .lock()
            .expect("exchange tracker lock is unpoisoned")
            .get(&(owner_subject.to_owned(), application_id, kind, resource_id))
            .is_some_and(|verified| verified == current_watermark)
    }

    pub(crate) fn clear(
        &self,
        owner_subject: &str,
        application_id: Id,
        kind: ResourceKind,
        resource_id: Id,
    ) {
        self.0
            .lock()
            .expect("exchange tracker lock is unpoisoned")
            .remove(&(owner_subject.to_owned(), application_id, kind, resource_id));
    }
}

pub(crate) async fn inspect_local_selection(
    state: &ResourceState,
    scope: &(impl StorageNamespace + Sync),
    kind: ResourceKind,
    resource_id: Id,
) -> ReplicaReadiness {
    let tracker = &state.readiness;
    let Some(databases) = state.databases.as_deref() else {
        return ReplicaReadiness::Pending;
    };
    match kind {
        ResourceKind::Sql => match databases.open_existing_for_pull(scope, resource_id) {
            Ok(Some(sql)) => {
                if sql.change_watermark().ok().flatten().is_some_and(|w| {
                    tracker.is_verified(
                        scope.user_sub(),
                        scope.application_id(),
                        ResourceKind::Sql,
                        resource_id,
                        &w,
                    )
                }) {
                    ReplicaReadiness::Synchronized
                } else if sql
                    .history_manifest()
                    .await
                    .is_ok_and(|manifest| !manifest.entries.is_empty())
                {
                    ReplicaReadiness::Local
                } else {
                    ReplicaReadiness::Pending
                }
            }
            Ok(None) | Err(_) => ReplicaReadiness::Pending,
        },
        ResourceKind::Kv => match databases.open_kv_existing(scope, resource_id) {
            Ok(Some(kv)) => {
                if kv.change_watermark().is_some_and(|w| {
                    tracker.is_verified(
                        scope.user_sub(),
                        scope.application_id(),
                        ResourceKind::Kv,
                        resource_id,
                        &w,
                    )
                }) {
                    ReplicaReadiness::Synchronized
                } else if kv
                    .read_page(None, 1)
                    .await
                    .is_ok_and(|entries| !entries.is_empty())
                {
                    ReplicaReadiness::Local
                } else {
                    ReplicaReadiness::Pending
                }
            }
            Ok(None) | Err(_) => ReplicaReadiness::Pending,
        },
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
                    let before = fs.metadata_watermark().await.ok();
                    let availability = fs.inspect_offline_readiness().await;
                    let verified = before.as_deref().is_some_and(|watermark| {
                        tracker.is_verified(
                            scope.user_sub(),
                            scope.application_id(),
                            ResourceKind::FileSystem,
                            resource_id,
                            watermark,
                        )
                    });
                    if fs.metadata_watermark().await.ok() != before {
                        return ReplicaReadiness::Incomplete;
                    }
                    match availability {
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
