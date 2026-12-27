use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use of_model::{
    id::Id,
    server::storage::selection::ReplicaReadiness,
    storage::{namespace::StorageNamespace, resource_catalog::ResourceKind},
};
use storage_service::database_runtime::DatabaseRuntime;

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
    tracker: &ExchangeTracker,
    databases: &DatabaseRuntime,
    scope: &impl StorageNamespace,
    kind: ResourceKind,
    resource_id: Id,
) -> ReplicaReadiness {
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
                    .export_snapshots()
                    .await
                    .is_ok_and(|snapshots| !snapshots.is_empty())
                {
                    ReplicaReadiness::Local
                } else {
                    ReplicaReadiness::Pending
                }
            }
            Ok(None) | Err(_) => ReplicaReadiness::Pending,
        },
        // Ticket 02 implements local filesystem readiness inspection.
        ResourceKind::FileSystem => ReplicaReadiness::Unknown,
    }
}
