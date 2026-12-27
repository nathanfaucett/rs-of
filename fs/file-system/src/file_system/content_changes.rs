#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::Ordering;
use std::{
    collections::BTreeSet,
    fmt::Debug,
    sync::{Arc, Weak},
};

use ofdb_kv::{ChangeSubscription, ChangeWork, Database, KvInvalidation};
use ofdb_platform::{MaybeSend, MaybeSync};
use serde::{Serialize, de::DeserializeOwned};

use crate::{Entry, Error, FileKind, FileSystem, managed_copy::ManagedCopy};

use super::{RETIREMENT_PREFIX, metadata_error, parse_metadata, retirement_key, visible_metadata};

/// In-memory progress for one content synchronization attachment.
#[derive(Debug)]
pub struct ContentChanges {
    owner: Weak<ManagedCopy>,
    subscription: ChangeSubscription,
    metadata_dirty: bool,
}

/// Current files selected at one metadata checkpoint.
#[derive(Debug)]
pub struct ContentWork<PeerId> {
    pub files: Vec<Entry<PeerId>>,
    pub full: bool,
    /// Number of path candidates examined, including entries that need no content.
    pub visited: usize,
    checkpoint: ChangeWork,
}

impl ContentChanges {
    /// Captures pending metadata changes before exchange.
    ///
    /// # Errors
    ///
    /// Returns an error if the checkpoint belongs to another Replica.
    pub fn begin_metadata<PeerId>(
        &mut self,
        fs: &FileSystem<PeerId>,
        database: &Database,
    ) -> Result<(ChangeWork, Vec<KvInvalidation>), Error>
    where
        PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
    {
        if !self.owner.ptr_eq(&Arc::downgrade(&fs.owner)) {
            return Err(Error::PermissionDenied);
        }
        let work = self.subscription.pending();
        let invalidations = if self.metadata_dirty {
            vec![KvInvalidation::All]
        } else {
            database.committed_invalidations(&work)
        };
        // A cancelled commit may become visible without a published invalidation.
        self.metadata_dirty = true;
        Ok((work, invalidations))
    }

    /// Acknowledges a completed metadata exchange.
    pub fn finish_metadata(&mut self, work: &ChangeWork) {
        self.subscription.acknowledge(work);
        self.metadata_dirty = false;
    }

    /// Advances progress through this checkpoint after content exchange succeeds.
    /// Returns false if this work belongs to a different attachment.
    pub fn acknowledge<PeerId>(&mut self, work: &ContentWork<PeerId>) -> bool {
        self.subscription.acknowledge(&work.checkpoint)
    }
}

impl<PeerId> FileSystem<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    /// Returns an opaque watermark of metadata commits and received content.
    ///
    /// # Errors
    ///
    /// Returns an error if the Replica or committed change signal is unavailable.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn change_watermark(&self) -> Result<String, Error> {
        let access = self.access().await?;
        let metadata = access.database().change_revision().ok_or(Error::Offline)?;
        let content = self.owner.content_revision.load(Ordering::Relaxed);
        drop(access);
        Ok(format!("{}:{metadata}:{content}", self.owner.change_epoch))
    }

    /// Starts a content attachment. Its first selection reads the current metadata.
    ///
    /// # Errors
    ///
    /// Returns an error if the Replica or committed change log is unavailable.
    pub async fn content_changes(&self) -> Result<ContentChanges, Error> {
        let subscription = self.access().await?.database().sync_document_changes()?;
        Ok(ContentChanges {
            owner: Arc::downgrade(&self.owner),
            subscription,
            metadata_dirty: false,
        })
    }

    /// Selects current Content Revisions after metadata reconciliation. A new
    /// attachment, explicit verification, or a gap uses one full metadata snapshot.
    ///
    /// # Errors
    ///
    /// Returns an error if the attachment belongs to another Replica or metadata is unavailable.
    pub async fn content_work(
        &self,
        changes: &mut ContentChanges,
        verify: bool,
    ) -> Result<ContentWork<PeerId>, Error> {
        if !changes.owner.ptr_eq(&Arc::downgrade(&self.owner)) {
            return Err(Error::PermissionDenied);
        }
        let access = self.access().await?;
        let execution = self.owner.execution.lock().await;
        let checkpoint = changes.subscription.pending();
        let invalidations = access.database().committed_invalidations(&checkpoint);
        let full = verify || invalidations.contains(&KvInvalidation::All);
        let metadata = access.metadata();
        let (entries, visited) = if full {
            let entries = visible_metadata(metadata).await?;
            let visited = entries.len();
            (entries, visited)
        } else {
            let keys: BTreeSet<_> = invalidations
                .into_iter()
                .filter_map(|change| match change {
                    KvInvalidation::Generation { key, .. }
                        if !key.starts_with(RETIREMENT_PREFIX) =>
                    {
                        Some(key)
                    }
                    _ => None,
                })
                .collect();
            let visited = keys.len();
            if keys.is_empty() {
                (Vec::new(), visited)
            } else {
                let mut transaction = metadata.transaction().await.map_err(metadata_error)?;
                let mut entries = Vec::new();
                for path in keys {
                    if transaction
                        .get(&retirement_key(&path))
                        .await
                        .map_err(metadata_error)?
                        .is_none()
                        && let Some(value) = transaction.get(&path).await.map_err(metadata_error)?
                    {
                        entries.push((path, value));
                    }
                }
                transaction
                    .rollback()
                    .await
                    .map(|()| (entries, visited))
                    .map_err(metadata_error)?
            }
        };
        drop(execution);
        drop(access);
        let files = entries
            .into_iter()
            .filter_map(|(path, value)| {
                let meta = parse_metadata(&path, value, self.valid_provider).ok()?;
                (meta.kind == FileKind::File).then_some(Entry { path, meta })
            })
            .collect();
        Ok(ContentWork {
            files,
            full,
            visited,
            checkpoint,
        })
    }
}
