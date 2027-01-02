use std::{
    fmt::{self, Debug},
    sync::Arc,
};

use ofdb_kv::history::KvHeads;
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::{OwnedMutexGuard, OwnedRwLockReadGuard};

use crate::{
    Error, FileSystem,
    managed_copy::{ManagedCopy, Storage},
};

/// Sole write access to a filesystem, from [`FileSystem::exclusive_history`].
pub struct ExclusiveFileSystem {
    copy: Arc<ManagedCopy>,
    storage: OwnedRwLockReadGuard<Option<Storage>>,
    _execution: OwnedMutexGuard<()>,
}

impl Debug for ExclusiveFileSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExclusiveFileSystem")
            .finish_non_exhaustive()
    }
}

impl ExclusiveFileSystem {
    /// Reads the metadata heads that no write can change while this access exists.
    /// Each file record names its exact content, so the heads also identify the content.
    ///
    /// # Errors
    ///
    /// Returns an error if the metadata cannot be read.
    pub async fn heads(&self) -> Result<Vec<KvHeads>, Error> {
        heads(self.storage.as_ref()).await
    }

    /// Refuses every later operation. [`FileSystem::remove_replica`] then removes the files.
    pub fn retire(self) {
        self.copy.refuse();
    }
}

impl<PeerId> FileSystem<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    /// Lists the native heads of the metadata, including tombstones.
    ///
    /// # Errors
    ///
    /// Returns an error if the filesystem is retired or the metadata cannot be read.
    pub async fn history_heads(&self) -> Result<Vec<KvHeads>, Error> {
        let replica = self.replica()?;
        replica.owner.refresh().await?;
        heads(replica.owner.admit().await?.as_ref()).await
    }

    /// Returns whether the metadata already holds every change up to `heads`.
    /// This says nothing about file content.
    ///
    /// # Errors
    ///
    /// Returns an error if the filesystem is retired or the metadata cannot be read.
    pub async fn contains_history(&self, heads: &[KvHeads]) -> Result<bool, Error> {
        let replica = self.replica()?;
        replica.owner.refresh().await?;
        let storage = replica.owner.admit().await?;
        metadata(storage.as_ref())?
            .contains_history(heads)
            .await
            .map_err(|error| Error::Metadata(error.to_string()))
    }

    /// Waits for the running change, then excludes every other change.
    /// This lets an owner check the history and retire the filesystem as one step.
    ///
    /// # Errors
    ///
    /// Returns an error if the filesystem is retired or unavailable.
    pub async fn exclusive_history(&self) -> Result<ExclusiveFileSystem, Error> {
        let copy = Arc::clone(&self.replica()?.owner);
        copy.refresh().await?;
        let storage = copy.admit_owned().await?;
        let execution = copy.wait(Arc::clone(&copy.execution).lock_owned()).await?;
        Ok(ExclusiveFileSystem {
            copy,
            storage,
            _execution: execution,
        })
    }
}

fn metadata(storage: Option<&Storage>) -> Result<&ofdb_kv::Database, Error> {
    storage
        .map(|storage| &storage.metadata)
        .ok_or(Error::PermissionDenied)
}

async fn heads(storage: Option<&Storage>) -> Result<Vec<KvHeads>, Error> {
    metadata(storage)?
        .history_heads()
        .await
        .map_err(|error| Error::Metadata(error.to_string()))
}
