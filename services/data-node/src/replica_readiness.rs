use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use of_model::{id::Id, storage::resource_catalog::ResourceKind};
type TrackerKey = (String, Id, ResourceKind, Id);

#[derive(Clone, Default)]
pub struct ExchangeTracker(Arc<Mutex<BTreeMap<TrackerKey, String>>>);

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
            .expect("exchange tracker lock is unpoisoned")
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
            .expect("exchange tracker lock is unpoisoned")
            .get(&(owner_subject.to_owned(), application_id, kind, resource_id))
            .is_some_and(|verified| verified == current_watermark)
    }

    pub fn clear(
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
