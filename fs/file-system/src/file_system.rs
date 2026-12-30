use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Debug, Display},
    io,
    ops::Deref,
    sync::{Arc, Mutex},
};
#[cfg(not(target_arch = "wasm32"))]
use std::{path::Path, sync::atomic::Ordering};

use bytes::Bytes;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use tokio::sync::{RwLockReadGuard, broadcast};
use uuid::Uuid;

use ofdb_kv::{Client, Database, Value};
use ofdb_platform::{MaybeSend, MaybeSync};

use crate::{
    Error, FileKind, FileMeta, OperationControl, RemoteOperation, Residency,
    content::{ContentObject, StagedObject},
    file_service::{LocalFileHandle, ScanPage, scan_page},
    managed_copy::{ManagedCopy, Storage},
    path::{directory, file},
    residency::ResidencyRules,
    stream::ReadStream,
};

#[cfg(not(target_arch = "wasm32"))]
use crate::native;
#[cfg(test)]
use crate::staged_content::{ContentAction, ContentStep};

mod content_changes;
mod hierarchy;

use hierarchy::{
    MoveDestination, Record, conflict_parent, metadata_key, moved_away, self_and_ancestors,
};
pub use hierarchy::{entry_key, parse_entry};

pub use content_changes::{ContentChanges, ContentWork};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileSystemReadiness {
    Empty,
    Incomplete,
    Passthrough,
    AvailableOffline,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(bound(deserialize = "PeerId: Ord + Deserialize<'de>"))]
pub struct Entry<PeerId = Uuid> {
    pub path: String,
    pub meta: FileMeta<PeerId>,
}

pub struct FileSystem<PeerId = Uuid>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    pub(crate) owner: Arc<ManagedCopy>,
    node_id: PeerId,
    pub(crate) valid_provider: Option<fn(&PeerId) -> bool>,
    residency: Arc<Mutex<ResidencyRules>>,
    pub(crate) changes: broadcast::Sender<()>,
    #[cfg(test)]
    pub(crate) content_fault: Mutex<Option<ContentStep>>,
    #[cfg(test)]
    pub(crate) content_action: Mutex<Option<ContentAction>>,
}

impl<PeerId> fmt::Debug for FileSystem<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileSystem")
            .field("node_id", &self.node_id)
            .finish_non_exhaustive()
    }
}

impl<PeerId> Clone for FileSystem<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn clone(&self) -> Self {
        Self {
            owner: Arc::clone(&self.owner),
            node_id: self.node_id.clone(),
            valid_provider: self.valid_provider,
            residency: Arc::clone(&self.residency),
            changes: self.changes.clone(),
            #[cfg(test)]
            content_fault: Mutex::new(None),
            #[cfg(test)]
            content_action: Mutex::new(None),
        }
    }
}

impl<PeerId> FileSystem<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    /// Opens a native filesystem root.
    ///
    /// # Errors
    ///
    /// Returns an error for storage, path, or lifecycle failures.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open(root: impl AsRef<Path>, node_id: PeerId) -> Result<Self, Error> {
        let owner = native::open(root.as_ref()).await?;
        Ok(Self::new(owner, node_id))
    }

    /// Opens or initializes a native Replica under an existing parent directory.
    ///
    /// # Errors
    ///
    /// Returns an error if the parent is missing or the filesystem is invalid or unavailable.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_replica(root: impl AsRef<Path>, node_id: PeerId) -> Result<Self, Error> {
        let owner = native::open_replica(root.as_ref()).await?;
        Ok(Self::new(owner, node_id))
    }

    /// Opens a persisted native filesystem without creating missing data.
    ///
    /// # Errors
    ///
    /// Returns an error if the filesystem is missing, invalid, or unavailable.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_existing(root: impl AsRef<Path>, node_id: PeerId) -> Result<Self, Error> {
        let owner = native::open_existing(root.as_ref()).await?;
        Ok(Self::new(owner, node_id))
    }

    /// Reopens a Replica with the root Residency retained by its owner.
    ///
    /// Restoring Full permits metadata access even if some synchronized file
    /// revisions are missing locally. A request to promote Residency must use
    /// `set_residency`, which checks that content is available.
    ///
    /// # Errors
    ///
    /// Returns an error if the Replica is unavailable or Passthrough cleanup fails.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_existing_with_residency(
        root: impl AsRef<Path>,
        node_id: PeerId,
        residency: Residency,
    ) -> Result<Self, Error> {
        let mut filesystem = Self::open_existing(root, node_id).await?;
        if residency == Residency::Passthrough {
            filesystem.set_residency("", residency).await?;
        } else {
            let mut rules = ResidencyRules::default();
            rules.set("", residency)?;
            filesystem.residency = Arc::new(Mutex::new(rules));
        }
        Ok(filesystem)
    }

    /// Removes an owner-managed native Replica and fences its current handles.
    /// The owner must block new opens until this call succeeds.
    ///
    /// # Errors
    ///
    /// Returns an error if safe retirement or removal cannot finish.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn remove_replica(root: impl AsRef<Path>) -> Result<(), Error> {
        native::remove_replica(root.as_ref()).await
    }

    #[cfg(all(target_arch = "wasm32", feature = "browser"))]
    pub async fn open_browser(root: String, node_id: PeerId) -> Result<Self, Error> {
        let owner = crate::browser::open(root).await?;
        let file_system = Self::new(owner, node_id);
        // Browser roots retain content by default, including after an interrupted fetch.
        file_system
            .residency
            .lock()
            .expect("residency lock poisoned")
            .set("", Residency::Full)?;
        Ok(file_system)
    }

    #[cfg_attr(
        all(target_arch = "wasm32", not(feature = "browser")),
        allow(dead_code)
    )]
    #[cfg_attr(
        all(target_arch = "wasm32", not(feature = "browser")),
        allow(dead_code)
    )]
    fn new(owner: Arc<ManagedCopy>, node_id: PeerId) -> Self {
        let changes = broadcast::channel(16).0;

        Self {
            owner,
            node_id,
            valid_provider: None,
            residency: Arc::new(Mutex::new(ResidencyRules::default())),
            changes,
            #[cfg(test)]
            content_fault: Mutex::new(None),
            #[cfg(test)]
            content_action: Mutex::new(None),
        }
    }

    /// Returns the residency rule for a path.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid path or an unavailable filesystem.
    ///
    /// # Panics
    ///
    /// Panics if the residency lock is poisoned.
    pub fn residency(&self, path: &str) -> Result<Residency, Error> {
        self.owner.check_available()?;
        self.residency
            .lock()
            .expect("residency lock poisoned")
            .get(path)
    }

    pub(crate) async fn store_content<S>(
        &self,
        entry: &Entry<PeerId>,
        stream: S,
        control: &OperationControl<PeerId>,
        peer: PeerId,
    ) -> Result<(), Error>
    where
        S: futures_core::Stream<Item = Result<Bytes, Error>>,
    {
        self.access()
            .await?
            .store_content(entry, stream, control, peer)
            .await
    }

    pub(crate) async fn access(&self) -> Result<FileSystemAccess<'_, PeerId>, Error> {
        self.owner.refresh().await?;
        Ok(FileSystemAccess {
            file_system: self,
            storage: self.owner.admit().await?,
        })
    }
    /// Changes a path residency rule and applies its content requirements.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid paths, unavailable content, or storage failures.
    pub async fn set_residency(&self, path: &str, residency: Residency) -> Result<(), Error> {
        self.access().await?.set_residency(path, residency).await
    }

    /// Validates a Residency change, then persists owner policy before applying it.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid paths, unavailable content, or storage failures.
    pub async fn set_residency_with_policy(
        &self,
        path: &str,
        residency: Residency,
        persist: impl FnOnce() -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.access()
            .await?
            .set_residency_checked(path, residency, None, persist)
            .await
    }

    /// Opens a local handle for a path and optional expected revision.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing path, stale revision, or storage failure.
    pub async fn open_handle(
        &self,
        request: crate::OpenRequest,
    ) -> Result<crate::LocalFileHandle<PeerId>, Error> {
        self.access().await?.open_handle(request).await
    }

    /// Reads one path entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid or missing path or a storage failure.
    pub async fn entry(&self, path: &str) -> Result<Entry<PeerId>, Error> {
        let access = self.access().await?;
        let _execution = self.owner.execution.lock().await;
        access.entry(path).await
    }

    /// Checks whether the path is a visible directory. Unlike [`FileSystem::entry`], it
    /// does not wait for other operations, so an admission decision can call it.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid or missing path or a storage failure.
    pub async fn is_directory(&self, path: &str) -> Result<bool, Error> {
        let entry = self.access().await?.entry(path).await?;
        Ok(entry.meta.kind == FileKind::Directory)
    }

    /// Checks whether the current file revision's content is stored locally without reading it.
    ///
    /// # Errors
    ///
    /// Returns false for an absent or stale entry. Returns an error for an invalid
    /// path, a directory, or a storage failure.
    pub async fn has_content(&self, path: &str) -> Result<bool, Error> {
        match self.access().await?.content_entry(path).await {
            Ok((_, stored)) => Ok(stored),
            Err(Error::NotFound | Error::StaleRevision) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Inspects whether the visible filesystem content is readable offline.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid metadata, content integrity mismatch, or storage failures.
    pub async fn inspect_offline_readiness(&self) -> Result<FileSystemReadiness, Error> {
        let access = self.access().await?;
        let _execution = self.owner.execution.lock().await;
        let root_residency = access.residency("")?;
        let raw_entries = access.scan_tree("").await?;
        let mut has_passthrough = root_residency == Residency::Passthrough;
        for (path, value) in &raw_entries {
            let meta = value.as_ref().map_err(metadata_error)?;
            if access.residency(path)? == Residency::Passthrough {
                has_passthrough = true;
            } else if meta.kind == FileKind::File {
                let Some(expected) = meta.content_digest else {
                    return Ok(FileSystemReadiness::Incomplete);
                };
                if !access
                    .content_store()
                    .has(meta.file_id, meta.revision)
                    .await?
                {
                    return Ok(FileSystemReadiness::Incomplete);
                }
                access
                    .verify_retained_digest(meta.file_id, meta.revision, expected)
                    .await?;
            }
        }
        drop(access);
        if has_passthrough {
            Ok(FileSystemReadiness::Passthrough)
        } else if raw_entries.is_empty() {
            Ok(FileSystemReadiness::Empty)
        } else {
            Ok(FileSystemReadiness::AvailableOffline)
        }
    }

    /// Returns whether any file under `path` is missing its current local content bytes.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid/missing paths or storage failures.
    pub async fn needs_content_materialization(&self, path: &str) -> Result<bool, Error> {
        let access = self.access().await?;
        let _execution = self.owner.execution.lock().await;
        directory(path)?;
        let entries = access.residency_entries(path).await?;
        if !path.is_empty() && !entries.iter().any(|entry| entry.path == path) {
            return Err(Error::NotFound);
        }
        for entry in entries {
            if entry.meta.kind == FileKind::File && !access.has_entry_content(&entry).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Returns the locally retained content length without fetching remote content.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid path, wrong file type, unavailable content, or storage failure.
    pub async fn local_content_len(&self, path: &str) -> Result<u64, Error> {
        self.access().await?.local_content_len(path).await
    }

    /// Reads a complete file.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid path, wrong file type, or content/storage failure.
    pub async fn read(&self, path: &str) -> Result<Vec<u8>, Error> {
        self.access().await?.read(path).await
    }

    /// Opens chunked reads for a file.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid chunk size, wrong file type, or storage failure.
    pub async fn stream(&self, path: &str, chunk_size: usize) -> Result<ReadStream, Error> {
        self.access().await?.stream(path, chunk_size).await
    }

    /// Atomically creates an empty regular file if the path does not exist.
    ///
    /// # Errors
    ///
    /// Returns an error for existing entries, invalid paths, residency restrictions, or
    /// content/storage failures.
    pub async fn create_file(&self, path: &str) -> Result<Entry<PeerId>, Error> {
        self.access().await?.create_file(path).await
    }

    /// Replaces a file with new content.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid paths, residency restrictions, or content/storage failures.
    pub async fn write(&self, path: &str, content: &[u8]) -> Result<Entry<PeerId>, Error> {
        self.access().await?.write(path, content).await
    }

    /// Writes bytes at an offset if the expected revision is current.
    ///
    /// # Errors
    ///
    /// Returns an error for stale revisions, residency restrictions, or content/storage failures.
    pub async fn write_at(
        &self,
        path: &str,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    ) -> Result<u32, Error> {
        self.access()
            .await?
            .write_at(path, expected_revision, offset, data)
            .await
    }

    /// Changes a file length if the expected revision is current.
    ///
    /// Extension fills new bytes with zeroes. The returned revision identifies the new content.
    ///
    /// # Errors
    ///
    /// Returns an error for stale revisions, wrong file types, residency restrictions, or
    /// content/storage failures.
    pub async fn truncate(
        &self,
        path: &str,
        expected_revision: Uuid,
        length: u64,
    ) -> Result<Uuid, Error> {
        self.access()
            .await?
            .truncate(path, expected_revision, length)
            .await
    }

    /// Appends content to a file.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid paths, residency restrictions, or content/storage failures.
    pub async fn append(&self, path: &str, content: &[u8]) -> Result<(), Error> {
        self.access().await?.append(path, content).await
    }

    /// Creates a directory and missing parent directories.
    ///
    /// # Errors
    ///
    /// Returns an error for path conflicts, residency restrictions, or storage failures.
    pub async fn create_dir(&self, path: &str) -> Result<Entry<PeerId>, Error> {
        self.access().await?.create_dir(path).await
    }

    /// Lists immediate directory children.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid path, wrong file type, or storage failure.
    pub async fn list(&self, path: &str) -> Result<Vec<Entry<PeerId>>, Error> {
        let access = self.access().await?;
        let _execution = self.owner.execution.lock().await;
        access.list(path).await
    }

    /// Scans one page of directory entries.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid cursor/limit, wrong file type, or storage failure.
    pub async fn scan(
        &self,
        path: &str,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ScanPage<PeerId>, Error> {
        let access = self.access().await?;
        let _execution = self.owner.execution.lock().await;
        access.scan(path, cursor, limit).await
    }

    /// Deletes a file or an empty directory.
    ///
    /// # Errors
    ///
    /// Returns an error if access, Residency, or metadata checks fail, or if the directory is not empty.
    pub async fn delete(&self, path: &str) -> Result<(), Error> {
        self.access().await?.delete(path).await
    }

    /// Permanently retires an immutable file path, even if it has not arrived yet.
    /// The marker is durable and synchronizes with peers. This is not secure erasure.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid paths, directories, non-Full Residency, or storage failure.
    pub async fn retire_file(&self, path: &str) -> Result<(), Error> {
        self.access().await?.retire_file(path).await
    }

    /// Renames a file or directory tree.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid paths, conflicts, residency restrictions, or storage failures.
    pub async fn rename(&self, from: &str, to: &str) -> Result<(), Error> {
        self.access().await?.rename(from, to).await
    }

    /// Returns the current content revision for a path.
    ///
    /// # Errors
    ///
    /// Returns an error for a missing path or storage failure.
    pub async fn revision(&self, path: &str) -> Result<Uuid, Error> {
        self.access().await?.revision(path).await
    }
}

pub(crate) struct FileSystemAccess<'a, PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    file_system: &'a FileSystem<PeerId>,
    storage: RwLockReadGuard<'a, Option<Storage>>,
}

impl<PeerId> Deref for FileSystemAccess<'_, PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    type Target = FileSystem<PeerId>;
    fn deref(&self) -> &Self::Target {
        self.file_system
    }
}

impl<PeerId> FileSystemAccess<'_, PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    fn storage(&self) -> &Storage {
        self.storage.as_ref().expect("admitted storage")
    }
    pub(crate) fn database(&self) -> &Database {
        &self.storage().metadata
    }
    fn metadata(&self) -> &Client {
        &self.storage().client
    }
    fn content_store(&self) -> &Arc<dyn ContentObject> {
        &self.storage().content
    }
    pub(crate) fn residency(&self, path: &str) -> Result<Residency, Error> {
        self.file_system
            .residency
            .lock()
            .expect("residency lock")
            .get(path)
    }
    pub async fn set_residency(&self, path: &str, residency: Residency) -> Result<(), Error> {
        self.set_residency_checked(path, residency, None, || Ok(()))
            .await
    }

    pub(crate) async fn set_residency_checked(
        &self,
        path: &str,
        residency: Residency,
        expected: Option<&[Entry<PeerId>]>,
        persist: impl FnOnce() -> Result<(), Error>,
    ) -> Result<(), Error> {
        let _execution = self.owner.execution.lock().await;
        directory(path)?;
        if residency == Residency::Full {
            let entries = self.residency_entries(path).await?;
            if expected.is_some_and(|expected| expected != entries) {
                return Err(Error::StaleRevision);
            }
            for entry in entries {
                if entry.meta.kind == FileKind::File {
                    if !self.has_entry_content(&entry).await? {
                        return Err(Error::ContentUnavailable);
                    }
                    let digest = entry.meta.content_digest.ok_or(Error::ContentIntegrity)?;
                    self.verify_retained_digest(entry.meta.file_id, entry.meta.revision, digest)
                        .await?;
                }
            }
        }
        persist()?;
        self.residency
            .lock()
            .expect("residency lock poisoned")
            .set(path, residency)?;
        if residency == Residency::Passthrough {
            self.evict_unreferenced(path).await?;
        }
        Ok(())
    }

    pub async fn open_handle(
        &self,
        request: crate::OpenRequest,
    ) -> Result<crate::LocalFileHandle<PeerId>, Error> {
        let entry = self.entry(&request.path).await?;
        let revision = self.revision(&request.path).await?;
        if request
            .revision
            .is_some_and(|expected| expected != revision)
        {
            return Err(Error::StaleRevision);
        }
        Ok(LocalFileHandle::new(
            self.file_system,
            request.path,
            revision,
            entry.meta.kind,
        ))
    }

    pub async fn entry(&self, path: &str) -> Result<Entry<PeerId>, Error> {
        directory(path)?;
        if path.is_empty() {
            return Err(Error::NotFound);
        }
        self.get(path)
            .await?
            .map(|meta| Entry {
                path: path.to_owned(),
                meta,
            })
            .ok_or(Error::NotFound)
    }

    pub(crate) async fn content_entry(&self, path: &str) -> Result<(Entry<PeerId>, bool), Error> {
        let _execution = self.owner.execution.lock().await;
        let entry = self.entry(path).await?;
        if entry.meta.kind == FileKind::Directory {
            return Err(Error::IsDirectory);
        }
        let stored = self.has_entry_content(&entry).await?;
        Ok((entry, stored))
    }

    pub async fn local_content_len(&self, path: &str) -> Result<u64, Error> {
        let _execution = self.owner.execution.lock().await;
        let entry = self.entry(path).await?;
        if entry.meta.kind == FileKind::Directory {
            return Err(Error::IsDirectory);
        }
        self.content_store()
            .content_len(entry.meta.file_id, entry.meta.revision)
            .await
    }

    pub async fn read(&self, path: &str) -> Result<Vec<u8>, Error> {
        let _execution = self.owner.execution.lock().await;
        let entry = self.entry(path).await?;
        if entry.meta.kind == FileKind::Directory {
            return Err(Error::IsDirectory);
        }
        self.content_store()
            .read(entry.meta.file_id, entry.meta.revision)
            .await
    }

    pub(crate) async fn read_range(
        &self,
        path: &str,
        revision: Uuid,
        offset: u64,
        length: u32,
    ) -> Result<Bytes, Error> {
        let _execution = self.owner.execution.lock().await;
        let entry = self.entry(path).await?;
        if entry.meta.revision != revision {
            return Err(Error::StaleRevision);
        }
        if entry.meta.kind == FileKind::Directory {
            return Err(Error::IsDirectory);
        }
        self.content_store()
            .read_range(entry.meta.file_id, revision, offset, length)
            .await
    }

    pub async fn stream(&self, path: &str, chunk_size: usize) -> Result<ReadStream, Error> {
        let _execution = self.owner.execution.lock().await;
        let entry = self.entry(path).await?;
        if entry.meta.kind == FileKind::Directory {
            return Err(Error::IsDirectory);
        }
        ReadStream::new(
            entry.path,
            entry.meta.file_id,
            entry.meta.revision,
            chunk_size,
            Arc::clone(&self.owner),
        )
    }

    pub async fn create_file(&self, path: &str) -> Result<Entry<PeerId>, Error> {
        let _execution = self.owner.execution.lock().await;
        file(path)?;
        self.require_available_path(path).await?;
        self.ensure_parent_directories(path).await?;
        if self.get(path).await?.is_some() {
            return Err(Error::AlreadyExists);
        }
        let mut meta = FileMeta::file(Uuid::now_v7(), self.node_id.clone());
        let mut stage = self.stage(meta.file_id, meta.revision).await?;
        self.stage_write(&mut *stage, &[]).await?;
        meta.content_digest = Some(stage.digest().await?);
        self.stage_sync(&mut *stage).await?;
        self.stage_publish(&mut *stage).await?;
        self.put(path, meta.clone()).await?;
        stage.commit();
        Ok(Entry {
            path: path.to_owned(),
            meta,
        })
    }

    pub async fn write(&self, path: &str, content: &[u8]) -> Result<Entry<PeerId>, Error> {
        let _execution = self.owner.execution.lock().await;
        file(path)?;
        self.require_available_path(path).await?;
        self.ensure_parent_directories(path).await?;
        let mut meta = match self.get(path).await? {
            Some(meta) if meta.kind == FileKind::Directory => return Err(Error::IsDirectory),
            Some(meta) => meta,
            None => FileMeta::file(Uuid::now_v7(), self.node_id.clone()),
        };
        meta.revision = Uuid::now_v7();
        meta.providers = BTreeSet::from([self.node_id.clone()]);
        let mut stage = self.stage(meta.file_id, meta.revision).await?;
        self.stage_write(&mut *stage, content).await?;
        meta.content_digest = Some(stage.digest().await?);
        self.stage_sync(&mut *stage).await?;
        self.stage_publish(&mut *stage).await?;
        self.put(path, meta.clone()).await?;
        stage.commit();
        Ok(Entry {
            path: path.to_owned(),
            meta,
        })
    }

    pub async fn write_at(
        &self,
        path: &str,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    ) -> Result<u32, Error> {
        let _execution = self.owner.execution.lock().await;
        self.write_at_inner(path, expected_revision, offset, data)
            .await
    }

    pub(crate) async fn write_at_inner(
        &self,
        path: &str,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    ) -> Result<u32, Error> {
        file(path)?;
        self.require_full(path)?;
        let entry = self.entry(path).await?;
        if entry.meta.kind == FileKind::Directory {
            return Err(Error::IsDirectory);
        }
        if self.revision(path).await? != expected_revision {
            return Err(Error::StaleRevision);
        }
        let invalid_input =
            |message| Error::Io(io::Error::new(io::ErrorKind::InvalidInput, message));
        let data_len =
            u64::try_from(data.len()).map_err(|_error| invalid_input("write is too large"))?;
        let length =
            u32::try_from(data.len()).map_err(|_error| invalid_input("write is too large"))?;
        let end = offset
            .checked_add(data_len)
            .ok_or_else(|| invalid_input("write offset is too large"))?;
        usize::try_from(end).map_err(|_error| invalid_input("write offset is too large"))?;
        let mut meta = entry.meta.clone();
        meta.revision = Uuid::now_v7();
        meta.providers = BTreeSet::from([self.node_id.clone()]);
        let mut stage = self.stage(meta.file_id, meta.revision).await?;
        stage.copy_from(meta.file_id, entry.meta.revision).await?;
        self.stage_write_at(&mut *stage, offset, &data).await?;
        meta.content_digest = Some(stage.digest().await?);
        self.stage_sync(&mut *stage).await?;
        self.stage_publish(&mut *stage).await?;
        self.put(path, meta).await?;
        stage.commit();
        Ok(length)
    }

    pub async fn truncate(
        &self,
        path: &str,
        expected_revision: Uuid,
        length: u64,
    ) -> Result<Uuid, Error> {
        let _execution = self.owner.execution.lock().await;
        file(path)?;
        self.require_full(path)?;
        let entry = self.entry(path).await?;
        if entry.meta.kind == FileKind::Directory {
            return Err(Error::IsDirectory);
        }
        if entry.meta.revision != expected_revision {
            return Err(Error::StaleRevision);
        }
        usize::try_from(length).map_err(|_error| {
            Error::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "content length is too large",
            ))
        })?;
        let mut meta = entry.meta.clone();
        meta.revision = Uuid::now_v7();
        meta.providers = BTreeSet::from([self.node_id.clone()]);
        let revision = meta.revision;
        let mut stage = self.stage(meta.file_id, meta.revision).await?;
        stage.copy_from(meta.file_id, entry.meta.revision).await?;
        self.stage_truncate(&mut *stage, length).await?;
        meta.content_digest = Some(stage.digest().await?);
        self.stage_sync(&mut *stage).await?;
        self.stage_publish(&mut *stage).await?;
        self.put(path, meta).await?;
        stage.commit();
        Ok(revision)
    }

    pub async fn append(&self, path: &str, content: &[u8]) -> Result<(), Error> {
        let _execution = self.owner.execution.lock().await;
        file(path)?;
        self.require_full(path)?;
        let entry = self.entry(path).await?;
        if entry.meta.kind == FileKind::Directory {
            return Err(Error::IsDirectory);
        }
        let mut meta = entry.meta.clone();
        meta.revision = Uuid::now_v7();
        meta.providers = BTreeSet::from([self.node_id.clone()]);
        let mut stage = self.stage(meta.file_id, meta.revision).await?;
        stage.copy_from(meta.file_id, entry.meta.revision).await?;
        self.stage_write_end(&mut *stage, content).await?;
        meta.content_digest = Some(stage.digest().await?);
        self.stage_sync(&mut *stage).await?;
        self.stage_publish(&mut *stage).await?;
        self.put(path, meta).await?;
        stage.commit();
        Ok(())
    }

    pub async fn create_dir(&self, path: &str) -> Result<Entry<PeerId>, Error> {
        let _execution = self.owner.execution.lock().await;
        file(path)?;
        self.require_available_path(path).await?;
        self.ensure_parent_directories(path).await?;
        match self.get(path).await? {
            Some(meta) if meta.kind == FileKind::Directory => Ok(Entry {
                path: path.to_owned(),
                meta,
            }),
            Some(_) => Err(Error::TypeConflict),
            None => {
                let meta = FileMeta::directory(Uuid::now_v7(), self.node_id.clone());
                self.put(path, meta.clone()).await?;
                Ok(Entry {
                    path: path.to_owned(),
                    meta,
                })
            }
        }
    }

    pub async fn list(&self, path: &str) -> Result<Vec<Entry<PeerId>>, Error> {
        directory(path)?;
        if !path.is_empty() {
            let entry = self.entry(path).await?;
            if entry.meta.kind != FileKind::Directory {
                return Err(Error::NotDirectory);
            }
        }
        self.list_prefix(path).await
    }

    pub async fn scan(
        &self,
        path: &str,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ScanPage<PeerId>, Error> {
        scan_page(self.list(path).await?, cursor, limit)
    }

    async fn retire_file(&self, path: &str) -> Result<(), Error> {
        let _execution = self.owner.execution.lock().await;
        file(path)?;
        if conflict_parent(path).is_some() {
            return Err(Error::InvalidPath);
        }
        self.require_full(path)?;
        if is_retired(self.metadata(), path).await? {
            return Ok(());
        }
        if self
            .get(path)
            .await?
            .is_some_and(|meta| meta.kind == FileKind::Directory)
        {
            return Err(Error::IsDirectory);
        }
        self.metadata()
            .set(&retirement_key(path), RETIREMENT_MARKER, None)
            .await
            .map_err(metadata_error)?;
        let _ = self.changes.send(());
        Ok(())
    }

    async fn require_available_path(&self, path: &str) -> Result<(), Error> {
        self.require_full(path)?;
        if self.retired_path(path).await? {
            return Err(Error::PermissionDenied);
        }
        if conflict_parent(path).is_some() && self.get(path).await?.is_none() {
            return Err(Error::InvalidPath);
        }
        Ok(())
    }

    pub async fn delete(&self, path: &str) -> Result<(), Error> {
        let _execution = self.owner.execution.lock().await;
        self.require_full(path)?;
        let entry = self.entry(path).await?;
        if entry.meta.kind == FileKind::Directory && !self.list(path).await?.is_empty() {
            return Err(Error::DirectoryNotEmpty);
        }
        self.metadata()
            .delete(&metadata_key(path, entry.meta.kind))
            .await
            .map_err(metadata_error)?;
        let _ = self.changes.send(());
        Ok(())
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "commit consumes the metadata transaction"
    )]
    pub async fn rename(&self, from: &str, to: &str) -> Result<(), Error> {
        let _execution = self.owner.execution.lock().await;
        file(from)?;
        file(to)?;
        self.require_full(from)?;
        self.require_available_path(to).await?;
        let entry = self.entry(from).await?;
        if self.get(to).await?.is_some() {
            return Err(Error::AlreadyExists);
        }
        if entry.meta.kind == FileKind::Directory && to.starts_with(&format!("{from}/")) {
            return Err(Error::InvalidPath);
        }
        let moves = self.rename_paths(from, to, entry.meta).await?;
        self.ensure_parent_directories(to).await?;
        let mut prepared = Vec::new();
        let mut destinations = Vec::new();
        for (source, destination, meta) in moves {
            let old = meta.clone();
            let source_revision = meta.revision;
            let mut meta = meta;
            if meta.kind == FileKind::Directory && meta.providers.is_empty() {
                meta.providers.insert(self.node_id.clone());
            }
            if meta.kind == FileKind::File
                && self
                    .content_store()
                    .has(meta.file_id, source_revision)
                    .await?
            {
                meta.revision = Uuid::now_v7();
                meta.providers = BTreeSet::from([self.node_id.clone()]);
                let mut stage = self.stage(meta.file_id, meta.revision).await?;
                stage.copy_from(meta.file_id, source_revision).await?;
                let digest = stage.digest().await?;
                if Some(digest) != meta.content_digest {
                    return Err(Error::ContentIntegrity);
                }
                self.stage_sync(&mut *stage).await?;
                self.stage_publish(&mut *stage).await?;
                prepared.push((stage, meta.file_id, meta.revision, digest));
            }
            destinations.push((
                metadata_key(&source, meta.kind),
                metadata_key(&destination, meta.kind),
                old,
                meta,
            ));
        }
        let mut transaction = self
            .metadata()
            .transaction()
            .await
            .map_err(metadata_error)?;
        for (source, destination, previous, meta) in destinations {
            self.move_entry(&mut transaction, &source, destination, previous, &meta)
                .await?;
        }
        transaction.commit().await.map_err(metadata_error)?;
        for (mut stage, file_id, revision, digest) in prepared {
            stage.commit();
            self.remember_verified(file_id, revision, digest);
        }
        let _ = self.changes.send(());
        Ok(())
    }

    async fn rename_paths(
        &self,
        from: &str,
        to: &str,
        meta: FileMeta<PeerId>,
    ) -> Result<Vec<(String, String, FileMeta<PeerId>)>, Error> {
        let mut moves = vec![(from.to_owned(), to.to_owned(), meta)];
        if moves[0].2.kind == FileKind::Directory {
            let prefix = format!("{from}/");
            for (path, meta) in self.scan_tree(from).await? {
                if path.starts_with(&prefix) {
                    let meta = meta?;
                    moves.push((path.clone(), format!("{to}{}", &path[from.len()..]), meta));
                }
            }
        }
        for (source, destination, _) in &moves {
            self.require_full(source)?;
            self.require_full(destination)?;
            if self.retired_path(destination).await? {
                return Err(Error::PermissionDenied);
            }
            file(destination)?;
            if destination != to && self.get(destination).await?.is_some() {
                return Err(Error::AlreadyExists);
            }
        }
        Ok(moves)
    }

    async fn move_entry(
        &self,
        transaction: &mut ofdb_kv::Transaction,
        source: &str,
        destination: String,
        mut previous: FileMeta<PeerId>,
        meta: &FileMeta<PeerId>,
    ) -> Result<(), Error> {
        // Even a logically vacant destination can contain an earlier move record.
        transaction
            .delete(&destination)
            .await
            .map_err(metadata_error)?;
        transaction
            .set(&destination, metadata_value(meta)?, None)
            .await
            .map_err(metadata_error)?;
        bind_local_revision(transaction, meta).await?;
        let generation = transaction
            .generation(&destination)
            .await
            .map_err(metadata_error)?
            .expect("new destination has a Generation");
        if previous.providers.is_empty() {
            previous.providers.insert(self.node_id.clone());
        }
        let record = Record {
            meta: previous,
            moved_to: Some(MoveDestination {
                key: destination,
                generation,
            }),
        };
        transaction
            .set(source, encode_metadata(&record)?, None)
            .await
            .map_err(metadata_error)
    }

    fn require_full(&self, path: &str) -> Result<(), Error> {
        (self.residency(path)? == Residency::Full)
            .then_some(())
            .ok_or(Error::PassthroughWrite)
    }

    pub(crate) async fn promotion_entries(&self, path: &str) -> Result<Vec<Entry<PeerId>>, Error> {
        let _execution = self.owner.execution.lock().await;
        directory(path)?;
        let entries = self.residency_entries(path).await?;
        if !path.is_empty() && !entries.iter().any(|entry| entry.path == path) {
            return Err(Error::NotFound);
        }
        Ok(entries)
    }

    async fn residency_entries(&self, path: &str) -> Result<Vec<Entry<PeerId>>, Error> {
        self.scan_tree(path)
            .await?
            .into_iter()
            .filter(|(entry_path, _)| within(path, entry_path))
            .filter_map(|(path_key, meta)| match meta {
                Ok(meta) => Some(Ok(Entry {
                    path: path_key,
                    meta,
                })),
                Err(_) if path.is_empty() => None,
                Err(error) => Some(Err(error)),
            })
            .collect()
    }

    pub(crate) async fn has_entry_content(&self, entry: &Entry<PeerId>) -> Result<bool, Error> {
        self.content_store()
            .has(entry.meta.file_id, entry.meta.revision)
            .await
    }

    async fn evict_unreferenced(&self, path: &str) -> Result<(), Error> {
        let entries = self
            .scan_tree("")
            .await?
            .into_iter()
            .filter_map(|(entry_path, meta)| match meta {
                Ok(meta) => Some(Ok((entry_path, meta))),
                Err(error) if !path.is_empty() && within(path, &entry_path) => Some(Err(error)),
                Err(_) => None,
            })
            .collect::<Result<Vec<_>, _>>()?;
        for (entry_path, meta) in &entries {
            if within(path, entry_path) && meta.kind == FileKind::File {
                let file_id = meta.file_id;
                let retained = entries.iter().any(|(other_path, other)| {
                    other_path != entry_path
                        && other.kind == FileKind::File
                        && other.file_id == file_id
                        && matches!(self.residency(other_path), Ok(Residency::Full))
                });
                if !retained {
                    self.owner
                        .verified
                        .lock()
                        .expect("verified revisions lock")
                        .retain(|key, _| !key.starts_with(file_id.as_bytes()));
                    self.content_store().remove(file_id).await?;
                }
            }
        }
        Ok(())
    }

    async fn ensure_parent_directories(&self, path: &str) -> Result<(), Error> {
        let mut parent = String::new();
        let components = path.split('/').collect::<Vec<_>>();
        for component in &components[..components.len() - 1] {
            if !parent.is_empty() {
                parent.push('/');
            }
            parent.push_str(component);
            if self.retired_path(&parent).await? {
                return Err(Error::NotDirectory);
            }
            match self.get(&parent).await? {
                Some(meta) if meta.kind == FileKind::Directory => {}
                Some(_) => return Err(Error::NotDirectory),
                None => {
                    self.put(
                        &parent,
                        FileMeta::directory(Uuid::now_v7(), self.node_id.clone()),
                    )
                    .await?;
                }
            }
        }
        Ok(())
    }

    pub async fn revision(&self, path: &str) -> Result<Uuid, Error> {
        self.get(path)
            .await?
            .map(|meta| meta.revision)
            .ok_or(Error::NotFound)
    }

    pub async fn verify_metadata_content(
        &self,
        file_id: Uuid,
        revision: Uuid,
        expected: [u8; 32],
    ) -> Result<(), Error> {
        let key = revision_key(file_id, revision);
        if self
            .owner
            .verified
            .lock()
            .expect("verified revisions lock")
            .get(&key)
            == Some(&expected)
        {
            return Ok(());
        }
        self.verify_retained_digest(file_id, revision, expected)
            .await
    }

    fn remember_verified(&self, file_id: Uuid, revision: Uuid, digest: [u8; 32]) {
        let mut verified = self.owner.verified.lock().expect("verified revisions lock");
        if verified.len() >= 1024 {
            verified.clear();
        }
        verified.insert(revision_key(file_id, revision), digest);
    }

    pub(crate) async fn verify_retained_digest(
        &self,
        file_id: Uuid,
        revision: Uuid,
        expected: [u8; 32],
    ) -> Result<(), Error> {
        let store = self.content_store();
        if !store.has(file_id, revision).await? {
            return Ok(());
        }
        let mut offset = 0;
        let mut digest = Sha256::new();
        loop {
            let bytes = store
                .read_range(file_id, revision, offset, crate::MAX_FILE_READ_LENGTH)
                .await?;
            if bytes.is_empty() {
                break;
            }
            offset += bytes.len() as u64;
            digest.update(bytes);
        }
        let actual: [u8; 32] = digest.finalize().into();
        if actual != expected {
            self.owner
                .verified
                .lock()
                .expect("verified revisions lock")
                .remove(&revision_key(file_id, revision));
            return Err(Error::ContentIntegrity);
        }
        self.remember_verified(file_id, revision, expected);
        Ok(())
    }

    pub(crate) async fn store_content<S>(
        &self,
        entry: &Entry<PeerId>,
        stream: S,
        control: &OperationControl<PeerId>,
        peer: PeerId,
    ) -> Result<(), Error>
    where
        S: futures_core::Stream<Item = Result<Bytes, Error>>,
    {
        let FileMeta {
            file_id,
            revision,
            content_digest,
            ..
        } = entry.meta;
        if !self
            .owner
            .wait(control.wait(self.matches_content_entry(entry)))
            .await???
        {
            return Err(Error::StaleRevision);
        }
        let mut stage = self.stage(file_id, revision).await?;
        futures_util::pin_mut!(stream);
        while let Some(chunk) = self.owner.wait(control.wait(stream.next())).await?? {
            self.stage_write(&mut *stage, &chunk?).await?;
        }
        let staged_digest = stage.digest().await?;
        self.stage_sync(&mut *stage).await?;
        let _execution = self
            .owner
            .wait(control.wait(self.owner.execution.lock()))
            .await??;
        if !self.matches_content_entry(entry).await? {
            return Err(Error::StaleRevision);
        }
        if Some(staged_digest) != content_digest {
            return Err(Error::ContentIntegrity);
        }
        let already_local = self.content_store().has(file_id, revision).await?;
        self.owner
            .wait(control.admit(peer, RemoteOperation::PublishContent { file_id, revision }))
            .await??;
        self.owner.check()?;
        if !already_local {
            self.stage_publish(&mut *stage).await?;
            stage.commit();
            self.remember_verified(file_id, revision, staged_digest);
            #[cfg(not(target_arch = "wasm32"))]
            self.owner.content_revision.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }

    async fn stage(&self, file_id: Uuid, revision: Uuid) -> Result<Box<dyn StagedObject>, Error> {
        self.content_store().stage(file_id, revision).await
    }

    async fn stage_write(&self, stage: &mut dyn StagedObject, bytes: &[u8]) -> Result<(), Error> {
        #[cfg(test)]
        self.content_checkpoint(ContentStep::Write)?;
        stage.write(bytes).await
    }

    async fn stage_write_at(
        &self,
        stage: &mut dyn StagedObject,
        offset: u64,
        bytes: &[u8],
    ) -> Result<(), Error> {
        #[cfg(test)]
        self.content_checkpoint(ContentStep::Write)?;
        stage.write_at(offset, bytes).await
    }

    async fn stage_write_end(
        &self,
        stage: &mut dyn StagedObject,
        bytes: &[u8],
    ) -> Result<(), Error> {
        #[cfg(test)]
        self.content_checkpoint(ContentStep::Write)?;
        stage.write_end(bytes).await
    }

    async fn stage_truncate(&self, stage: &mut dyn StagedObject, length: u64) -> Result<(), Error> {
        #[cfg(test)]
        self.content_checkpoint(ContentStep::Write)?;
        stage.truncate(length).await
    }

    async fn stage_sync(&self, stage: &mut dyn StagedObject) -> Result<(), Error> {
        #[cfg(test)]
        self.content_checkpoint(ContentStep::Sync)?;
        stage.sync().await
    }

    async fn stage_publish(&self, stage: &mut dyn StagedObject) -> Result<(), Error> {
        #[cfg(test)]
        self.content_checkpoint(ContentStep::Publish)?;
        stage.publish().await
    }

    #[cfg(test)]
    fn content_checkpoint(&self, step: ContentStep) -> Result<(), Error> {
        let action = {
            let mut action = self.content_action.lock().expect("content action lock");
            if action.as_ref().is_some_and(|(at, _)| *at == step) {
                action.take()
            } else {
                None
            }
        };
        if let Some((_, action)) = action {
            action();
        }
        let injected = {
            let mut fault = self.content_fault.lock().expect("content fault lock");
            if *fault == Some(step) {
                fault.take();
                true
            } else {
                false
            }
        };
        if injected {
            Err(io::Error::other(format!("injected {step:?} failure")).into())
        } else {
            Ok(())
        }
    }

    async fn matches_content_entry(&self, entry: &Entry<PeerId>) -> Result<bool, Error> {
        Ok(self.get(&entry.path).await?.is_some_and(|meta| {
            meta.kind == FileKind::File
                && meta.file_id == entry.meta.file_id
                && meta.revision == entry.meta.revision
                && meta.content_digest == entry.meta.content_digest
        }))
    }

    pub(crate) async fn get(&self, path: &str) -> Result<Option<FileMeta<PeerId>>, Error> {
        self.resolve(path).await
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "commit consumes the metadata transaction"
    )]
    async fn put(&self, path: &str, meta: FileMeta<PeerId>) -> Result<(), Error> {
        #[cfg(test)]
        self.content_checkpoint(ContentStep::Metadata)?;
        let key = metadata_key(path, meta.kind);
        let replace_move = self
            .metadata()
            .get(&key)
            .await
            .map_err(metadata_error)?
            .and_then(|value| parse_entry(&key, value, self.valid_provider).ok())
            .and_then(|record| record.moved_to)
            .is_some();
        let mut transaction = self
            .metadata()
            .transaction()
            .await
            .map_err(metadata_error)?;
        if replace_move {
            transaction.delete(&key).await.map_err(metadata_error)?;
        }
        bind_local_revision(&mut transaction, &meta).await?;
        transaction
            .set(&key, metadata_value(&meta)?, None)
            .await
            .map_err(metadata_error)?;
        transaction.commit().await.map_err(metadata_error)?;
        if let Some(digest) = meta.content_digest {
            self.remember_verified(meta.file_id, meta.revision, digest);
        }
        let _ = self.changes.send(());
        Ok(())
    }
}

// A separate key gives retirement precedence without dropping late file history.
pub const RETIREMENT_PREFIX: &str = "/retired/";
pub const RETIREMENT_MARKER: Value = Value::Bool(true);

fn retirement_key(path: &str) -> String {
    format!("{RETIREMENT_PREFIX}{path}")
}

/// Checks the permanent marker for a path.
///
/// # Errors
///
/// Returns an error if the marker cannot be read or is invalid.
pub async fn is_retired(client: &Client, path: &str) -> Result<bool, Error> {
    match client
        .get(&retirement_key(path))
        .await
        .map_err(metadata_error)?
    {
        None => Ok(false),
        Some(Value::Bool(true)) => Ok(true),
        Some(_) => Err(metadata_error(format_args!(
            "{path}: invalid retirement marker"
        ))),
    }
}

/// Returns one metadata snapshot without retired paths or internal markers.
///
/// # Errors
///
/// Returns an error if metadata cannot be scanned.
pub async fn visible_metadata(
    database: &Database,
    client: &Client,
) -> Result<Vec<(String, Value)>, Error> {
    #[derive(Deserialize)]
    struct MoveRecord {
        moved_to: Option<MoveDestination>,
    }
    let entries: BTreeMap<_, _> = client
        .scan_prefix("")
        .await
        .map_err(metadata_error)?
        .into_iter()
        .collect();
    let mut visible = Vec::new();
    for (key, value) in &entries {
        let (path, _) = entry_key(key);
        if key.starts_with('/')
            || self_and_ancestors(path).any(|path| entries.contains_key(&retirement_key(path)))
        {
            continue;
        }
        if let Ok(record) = decode_metadata::<MoveRecord>(value.clone())
            && let Some(destination) = record.moved_to
            && moved_away(database, &destination).await?
        {
            continue;
        }
        visible.push((path.to_owned(), value.clone()));
    }
    Ok(visible)
}

fn within(scope: &str, path: &str) -> bool {
    scope.is_empty() || path == scope || path.starts_with(&format!("{scope}/"))
}

fn metadata_value<PeerId>(meta: &FileMeta<PeerId>) -> Result<Value, Error>
where
    PeerId: Serialize,
{
    encode_metadata(meta)
}

fn encode_metadata(value: &impl Serialize) -> Result<Value, Error> {
    serde_json::to_vec(value)
        .map(Value::Blob)
        .map_err(metadata_error)
}

#[must_use]
pub fn revision_key(file_id: Uuid, revision: Uuid) -> [u8; 32] {
    let mut key = [0; 32];
    key[..16].copy_from_slice(file_id.as_bytes());
    key[16..].copy_from_slice(revision.as_bytes());
    key
}

async fn bind_local_revision<PeerId: MaybeSync>(
    tx: &mut ofdb_kv::Transaction,
    meta: &FileMeta<PeerId>,
) -> Result<(), Error> {
    if let Some(digest) = meta.content_digest
        && !tx
            .bind_local(&revision_key(meta.file_id, meta.revision), &digest)
            .await
            .map_err(metadata_error)?
    {
        return Err(Error::ContentIntegrity);
    }
    Ok(())
}

fn decode_metadata<T: DeserializeOwned>(value: Value) -> Result<T, Error> {
    match value {
        Value::Blob(bytes) => serde_json::from_slice(&bytes).map_err(metadata_error),
        _ => Err(metadata_error("metadata value is not Blob JSON")),
    }
}

fn validate_metadata<PeerId: Ord>(
    path: &str,
    meta: &FileMeta<PeerId>,
    valid_provider: Option<fn(&PeerId) -> bool>,
) -> Result<(), Error> {
    file(path)?;
    if meta.file_id.is_nil() || meta.revision.is_nil() {
        return Err(metadata_error(
            "missing File Entry identity or Content Revision",
        ));
    }
    if (meta.kind == FileKind::File) != meta.content_digest.is_some() {
        return Err(metadata_error("invalid content digest for entry kind"));
    }
    if meta.mode & !0o7777 != 0 {
        return Err(metadata_error("invalid mode"));
    }
    if meta.providers.is_empty()
        || valid_provider.is_some_and(|valid| !meta.providers.iter().all(valid))
    {
        return Err(metadata_error("invalid provider identity"));
    }
    Ok(())
}

fn metadata_error(error: impl Display) -> Error {
    Error::Metadata(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::{Error, FileMeta, Uuid, Value, decode_metadata, metadata_value};

    #[test]
    fn metadata_codec_writes_blob_json_and_rejects_alternate_json() {
        let meta = FileMeta::file(Uuid::now_v7(), 1_u8);
        let expected = serde_json::to_value(&meta).expect("metadata JSON");
        let encoded = metadata_value(&meta).expect("encode metadata");
        assert!(matches!(encoded, Value::Blob(_)));
        assert_eq!(
            decode_metadata::<serde_json::Value>(encoded).expect("decode blob"),
            expected
        );

        let alternate = Value::Json(ofdb_kv::JsonValue::from(expected));
        let error = decode_metadata::<serde_json::Value>(alternate)
            .expect_err("alternate JSON must be rejected");
        assert!(matches!(error, Error::Metadata(_)));
    }
}
