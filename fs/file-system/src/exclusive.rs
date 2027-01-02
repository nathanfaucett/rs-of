use std::fmt::{self, Debug};

use ofdb_kv::history::KvHeads;
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::{MutexGuard, RwLockReadGuard};

use crate::{
    Error, FileSystem,
    managed_copy::{ManagedCopy, Storage},
};

/// Sole write access to a filesystem, from [`FileSystem::exclusive_history`].
pub struct ExclusiveFileSystem<'a> {
    copy: &'a ManagedCopy,
    storage: RwLockReadGuard<'a, Option<Storage>>,
    _execution: MutexGuard<'a, ()>,
}

impl Debug for ExclusiveFileSystem<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExclusiveFileSystem")
            .finish_non_exhaustive()
    }
}

impl ExclusiveFileSystem<'_> {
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
        self.owner.refresh().await?;
        heads(self.owner.admit().await?.as_ref()).await
    }

    /// Returns whether the metadata already holds every change up to `heads`.
    /// This says nothing about file content.
    ///
    /// # Errors
    ///
    /// Returns an error if the filesystem is retired or the metadata cannot be read.
    pub async fn contains_history(&self, heads: &[KvHeads]) -> Result<bool, Error> {
        self.owner.refresh().await?;
        let storage = self.owner.admit().await?;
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
    pub async fn exclusive_history(&self) -> Result<ExclusiveFileSystem<'_>, Error> {
        self.owner.refresh().await?;
        let storage = self.owner.admit().await?;
        let execution = self.owner.wait(self.owner.execution.lock()).await?;
        Ok(ExclusiveFileSystem {
            copy: &self.owner,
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
