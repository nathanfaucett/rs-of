#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::Ordering;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Debug,
    sync::{Arc, Weak},
};

use ofdb_kv::{ChangeSubscription, ChangeWork, Database, KvInvalidation, history::Continuation};
use ofdb_platform::{MaybeSend, MaybeSync};
use serde::{Serialize, de::DeserializeOwned};

use crate::{Entry, Error, FileKind, FileSystem, managed_copy::ManagedCopy};

use super::{RETIREMENT_PREFIX, entry_key, metadata_error};

const PAGE_SIZE: usize = 64;

/// In-memory progress for one content synchronization attachment.
#[derive(Debug)]
pub struct ContentChanges {
    owner: Weak<ManagedCopy>,
    subscription: ChangeSubscription,
    continuation: Continuation,
    retry_full: bool,
}

/// Current files selected at one metadata checkpoint.
#[derive(Debug)]
pub struct ContentWork<PeerId> {
    pub files: Vec<Entry<PeerId>>,
    pub full: bool,
    /// Number of path candidates examined, including entries that need no content.
    pub visited: usize,
    pub next: Option<String>,
    checkpoint: ChangeWork,
}

impl ContentChanges {
    /// Waits for the next metadata commit, including metadata received from a peer.
    /// Returns false once the Replica closes. This does not keep the Replica open.
    pub async fn changed(&mut self) -> bool {
        self.subscription.changed().await
    }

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
        let invalidations = if self.retry_full {
            vec![KvInvalidation::All]
        } else {
            database.committed_invalidations(&work)
        };
        self.retry_full = true;
        Ok((work, invalidations))
    }

    #[doc(hidden)]
    pub const fn metadata_continuation(&mut self) -> &mut Continuation {
        &mut self.continuation
    }

    /// Acknowledges a completed metadata exchange.
    pub fn finish_metadata(&mut self, work: &ChangeWork) {
        self.subscription.acknowledge(work);
        self.retry_full = false;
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

    /// Returns an opaque watermark of metadata commits.
    ///
    /// # Errors
    ///
    /// Returns an error if the Replica or committed change signal is unavailable.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn metadata_watermark(&self) -> Result<String, Error> {
        let access = self.access().await?;
        let metadata = access.database().change_revision().ok_or(Error::Offline)?;
        drop(access);
        Ok(format!("{}:{metadata}", self.owner.change_epoch))
    }

    /// Starts a content attachment. Its first selection reads the current metadata.
    ///
    /// # Errors
    ///
    /// Returns an error if the Replica or committed change log is unavailable.
    pub async fn content_changes(&self) -> Result<ContentChanges, Error> {
        let subscription = self.access().await?.database().sync_changes()?;
        Ok(ContentChanges {
            owner: Arc::downgrade(&self.owner),
            subscription,
            continuation: Continuation::default(),
            retry_full: false,
        })
    }

    /// Selects current Content Revisions after metadata reconciliation. A new
    /// attachment, explicit verification, or a gap starts a paged metadata scan.
    ///
    /// # Errors
    ///
    /// Returns an error if the attachment belongs to another Replica or metadata is unavailable.
    pub async fn content_work(
        &self,
        changes: &mut ContentChanges,
        verify: bool,
    ) -> Result<ContentWork<PeerId>, Error> {
        self.content_work_after(changes, verify, None).await
    }

    /// Selects a page after the previous page's continuation.
    ///
    /// # Errors
    ///
    /// Returns an error if the attachment belongs to another Replica or metadata is unavailable.
    pub async fn content_work_after(
        &self,
        changes: &mut ContentChanges,
        verify: bool,
        after: Option<&str>,
    ) -> Result<ContentWork<PeerId>, Error> {
        if !changes.owner.ptr_eq(&Arc::downgrade(&self.owner)) {
            return Err(Error::PermissionDenied);
        }
        let access = self.access().await?;
        let execution = self.owner.execution.lock().await;
        #[cfg(target_arch = "wasm32")]
        access
            .database()
            .refresh_commit_hints()
            .await
            .map_err(metadata_error)?;
        let checkpoint = changes.subscription.pending();
        let invalidations = access.database().committed_invalidations(&checkpoint);
        let full = after.is_some() || verify || invalidations.contains(&KvInvalidation::All);
        let mut entries = BTreeMap::new();
        let (visited, next) = if full {
            let page = access
                .database()
                .read_page(after, PAGE_SIZE)
                .await
                .map_err(metadata_error)?;
            let visited = page.len();
            let next = page
                .last()
                .filter(|_| visited == PAGE_SIZE)
                .map(|(path, _)| path.clone());
            for (key, value) in page {
                let (path, kind) = entry_key(&key);
                if value.is_some() && kind == FileKind::File && !key.starts_with('/') {
                    for entry in access.affected_files(path, false).await? {
                        entries.insert(entry.path.clone(), entry);
                    }
                }
            }
            (visited, next)
        } else {
            let keys: BTreeSet<_> = invalidations
                .into_iter()
                .filter_map(|change| match change {
                    KvInvalidation::Generation { key, .. } => Some(
                        key.strip_prefix(RETIREMENT_PREFIX)
                            .unwrap_or_else(|| entry_key(&key).0)
                            .to_owned(),
                    ),
                    KvInvalidation::All => None,
                })
                .collect();
            let visited = keys.len();
            for key in keys {
                for entry in access.affected_files(&key, true).await? {
                    entries.insert(entry.path.clone(), entry);
                }
            }
            (visited, None)
        };
        drop(execution);
        drop(access);
        let files = entries.into_values().collect();
        Ok(ContentWork {
            files,
            full,
            visited,
            next,
            checkpoint,
        })
    }
}
