use std::{
    collections::BTreeMap,
    fmt,
    sync::{Arc, Weak},
};

use file_system::{ContentChanges, FileSystem, FileSystemId};
use iroh::EndpointId;
use storage_service::ResourceOwner;
use tokio::sync::Mutex;
use uuid::Uuid;

const MAX_CHECKPOINTS: usize = 256;

/// The Resource and the User that a checkpoint belongs to.
#[derive(Clone, PartialEq)]
pub(super) struct Holder {
    pub owner: ResourceOwner,
    pub caller: String,
    pub id: FileSystemId,
}

struct Checkpoint {
    holder: Holder,
    replica: Weak<FileSystem<EndpointId>>,
    changes: ContentChanges,
}

/// Lets the next metadata exchange of a browser Replica send only later changes.
#[derive(Default)]
pub(super) struct MetadataCheckpoints(Mutex<BTreeMap<Uuid, Checkpoint>>);

impl fmt::Debug for MetadataCheckpoints {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MetadataCheckpoints")
            .finish_non_exhaustive()
    }
}

impl MetadataCheckpoints {
    pub async fn take(
        &self,
        token: Uuid,
        holder: &Holder,
        files: &Arc<FileSystem<EndpointId>>,
    ) -> Option<ContentChanges> {
        let mut checkpoints = self.0.lock().await;
        let checkpoint = checkpoints.get(&token)?;
        if checkpoint.holder != *holder || !checkpoint.replica.ptr_eq(&Arc::downgrade(files)) {
            return None;
        }
        checkpoints
            .remove(&token)
            .map(|checkpoint| checkpoint.changes)
    }

    pub async fn insert(
        &self,
        token: Uuid,
        holder: Holder,
        files: &Arc<FileSystem<EndpointId>>,
        changes: ContentChanges,
    ) {
        let mut checkpoints = self.0.lock().await;
        if checkpoints.contains_key(&token) {
            return;
        }
        if checkpoints.len() == MAX_CHECKPOINTS {
            checkpoints.pop_first();
        }
        checkpoints.insert(
            token,
            Checkpoint {
                holder,
                replica: Arc::downgrade(files),
                changes,
            },
        );
    }
}
