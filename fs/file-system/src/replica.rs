#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Debug, Display},
    io,
    ops::Deref,
    sync::{Arc, Mutex, MutexGuard, atomic::Ordering},
};

use bytes::Bytes;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use tokio::sync::{MutexGuard as AsyncMutexGuard, RwLockReadGuard, broadcast};
use uuid::Uuid;

use ofdb_kv::{Client, Database, Value};
use ofdb_platform::{MaybeSend, MaybeSync};

use crate::{
    Error, FileKind, FileMeta, OperationControl, RemoteOperation, Residency,
    batch::{Batch, Pending, Stage, Write},
    content::{ContentObject, StagedObject},
    file_service::{ScanPage, scan_page},
    managed_copy::{ManagedCopy, Storage},
    path::{directory, file},
    residency::ResidencyRules,
};

#[cfg(not(target_arch = "wasm32"))]
use crate::native;
#[cfg(test)]
use crate::staged_content::{ContentAction, ContentStep};

mod content_changes;
mod hierarchy;
mod operations;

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

/// One open root of an embedded File System.
pub struct Replica<PeerId = Uuid>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    pub(crate) owner: Arc<ManagedCopy>,
    node_id: PeerId,
    pub(crate) valid_provider: Option<fn(&PeerId) -> bool>,
    /// The root has no peer identity, so it cannot synchronize.
    local_only: bool,
    residency: Mutex<ResidencyRules>,
    pub(crate) changes: broadcast::Sender<()>,
    #[cfg(test)]
    pub(crate) content_fault: Mutex<Option<ContentStep>>,
    #[cfg(test)]
    pub(crate) content_action: Mutex<Option<ContentAction>>,
}

impl<PeerId> fmt::Debug for Replica<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Replica")
            .field("node_id", &self.node_id)
            .finish_non_exhaustive()
    }
}

impl<PeerId> Replica<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open(root: impl AsRef<Path>, node_id: PeerId) -> Result<Self, Error> {
        let owner = native::open(root.as_ref()).await?;
        Ok(Self::new(owner, node_id))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_replica(root: impl AsRef<Path>, node_id: PeerId) -> Result<Self, Error> {
        let owner = native::open_replica(root.as_ref()).await?;
        Ok(Self::new(owner, node_id))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_existing(root: impl AsRef<Path>, node_id: PeerId) -> Result<Self, Error> {
        let owner = native::open_existing(root.as_ref()).await?;
        Ok(Self::new(owner, node_id))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_existing_with_residency(
        root: impl AsRef<Path>,
        node_id: PeerId,
        residency: Residency,
    ) -> Result<Self, Error> {
        let replica = Self::open_existing(root, node_id).await?;
        if residency == Residency::Full {
            return Ok(replica.full());
        }
        replica.set_residency("", residency).await?;
        Ok(replica)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn remove_replica(root: impl AsRef<Path>) -> Result<(), Error> {
        native::remove_replica(root.as_ref()).await
    }

    #[cfg(all(target_arch = "wasm32", feature = "browser"))]
    pub async fn open_browser(root: String, node_id: PeerId) -> Result<Self, Error> {
        // Browser roots retain content by default, including after an interrupted fetch.
        Ok(Self::new(crate::browser::open(root).await?, node_id).full())
    }

    #[cfg_attr(
        all(target_arch = "wasm32", not(feature = "browser")),
        allow(dead_code)
    )]
    pub(crate) fn new(owner: Arc<ManagedCopy>, node_id: PeerId) -> Self {
        Self {
            owner,
            node_id,
            valid_provider: None,
            local_only: false,
            residency: Mutex::default(),
            changes: broadcast::channel(16).0,
            #[cfg(test)]
            content_fault: Mutex::new(None),
            #[cfg(test)]
            content_action: Mutex::new(None),
        }
    }

    /// Retains all content without checking which revisions are stored locally.
    pub(crate) fn full(self) -> Self {
        self.residency
            .lock()
            .expect("residency lock poisoned")
            .set("", Residency::Full)
            .expect("the root path is valid");
        self
    }

    pub(crate) const fn local_only(mut self) -> Self {
        self.local_only = true;
        self
    }

    #[cfg(all(target_arch = "wasm32", feature = "browser"))]
    pub(crate) const fn validate_providers(mut self, valid: fn(&PeerId) -> bool) -> Self {
        self.valid_provider = Some(valid);
        self
    }

    /// Checks that this root can synchronize.
    pub(crate) const fn synchronizes(&self) -> Result<(), Error> {
        if self.local_only {
            return Err(Error::Unsupported(
                "local-only filesystem cannot synchronize",
            ));
        }
        Ok(())
    }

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

    pub(crate) async fn access(&self) -> Result<ReplicaAccess<'_, PeerId>, Error> {
        self.access_with(Arc::default(), None).await
    }

    /// Admits one operation of a transaction that pinned a root revision.
    async fn access_with(
        &self,
        batch: SharedBatch<PeerId>,
        pinned: Option<u64>,
    ) -> Result<ReplicaAccess<'_, PeerId>, Error> {
        self.owner.refresh().await?;
        Ok(ReplicaAccess {
            replica: self,
            storage: self.owner.admit().await?,
            batch,
            pinned,
        })
    }

    pub async fn set_residency(&self, path: &str, residency: Residency) -> Result<(), Error> {
        self.access().await?.set_residency(path, residency).await
    }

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

    pub(crate) async fn visible_entry(&self, path: &str) -> Result<Entry<PeerId>, Error> {
        let access = self.access().await?;
        let _execution = access.execute().await?;
        access.entry(path).await
    }

    pub async fn inspect_offline_readiness(&self) -> Result<FileSystemReadiness, Error> {
        let access = self.access().await?;
        let _execution = access.execute().await?;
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

    pub async fn needs_content_materialization(&self, path: &str) -> Result<bool, Error> {
        let access = self.access().await?;
        let _execution = access.execute().await?;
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
}

type SharedBatch<PeerId> = Arc<Mutex<Batch<PeerId>>>;

/// One admitted operation. Without a pinned revision, it commits its own writes.
pub struct ReplicaAccess<'a, PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    replica: &'a Replica<PeerId>,
    storage: RwLockReadGuard<'a, Option<Storage>>,
    batch: SharedBatch<PeerId>,
    pinned: Option<u64>,
}

impl<PeerId> Deref for ReplicaAccess<'_, PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    type Target = Replica<PeerId>;
    fn deref(&self) -> &Self::Target {
        self.replica
    }
}

impl<'a, PeerId> ReplicaAccess<'a, PeerId>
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
        self.replica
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
        let _execution = self.execute().await?;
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
        let _execution = self.execute().await?;
        let entry = self.entry(path).await?;
        if entry.meta.kind == FileKind::Directory {
            return Err(Error::IsDirectory);
        }
        let stored = self.has_entry_content(&entry).await?;
        Ok((entry, stored))
    }

    pub async fn local_content_len(&self, path: &str) -> Result<u64, Error> {
        let _execution = self.execute().await?;
        let entry = self.entry(path).await?;
        if entry.meta.kind == FileKind::Directory {
            return Err(Error::IsDirectory);
        }
        self.content_store()
            .content_len(entry.meta.file_id, entry.meta.revision)
            .await
    }

    pub async fn read(&self, path: &str) -> Result<Vec<u8>, Error> {
        let _execution = self.execute().await?;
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
        let _execution = self.execute().await?;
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

    /// Reads part of a revision that a reader opened earlier. A replaced revision stays
    /// readable until cleanup; a retired path does not.
    pub(crate) async fn read_opened(
        &self,
        entry: &Entry<PeerId>,
        offset: u64,
        length: u32,
    ) -> Result<Bytes, Error> {
        let _execution = self.execute().await?;
        if self.is_retired(&entry.path).await? {
            return Err(Error::NotFound);
        }
        self.content_store()
            .read_range(entry.meta.file_id, entry.meta.revision, offset, length)
            .await
    }

    pub async fn create_file(&self, path: &str) -> Result<Entry<PeerId>, Error> {
        let _execution = self.execute().await?;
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
        self.publish(stage, &meta).await?;
        self.put(path, &meta).await?;
        self.settle().await?;
        Ok(Entry {
            path: path.to_owned(),
            meta,
        })
    }

    pub async fn write(&self, path: &str, content: &[u8]) -> Result<Entry<PeerId>, Error> {
        let _execution = self.execute().await?;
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
        self.publish(stage, &meta).await?;
        self.put(path, &meta).await?;
        self.settle().await?;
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
    ) -> Result<Uuid, Error> {
        let _execution = self.execute().await?;
        self.write_at_inner(path, expected_revision, offset, data)
            .await
    }

    pub(crate) async fn write_at_inner(
        &self,
        path: &str,
        expected_revision: Uuid,
        offset: u64,
        data: Bytes,
    ) -> Result<Uuid, Error> {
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
        let end = offset
            .checked_add(data_len)
            .ok_or_else(|| invalid_input("write offset is too large"))?;
        usize::try_from(end).map_err(|_error| invalid_input("write offset is too large"))?;
        let mut meta = entry.meta.clone();
        meta.revision = Uuid::now_v7();
        meta.providers = BTreeSet::from([self.node_id.clone()]);
        let revision = meta.revision;
        let mut stage = self.stage(meta.file_id, meta.revision).await?;
        stage.copy_from(meta.file_id, entry.meta.revision).await?;
        self.stage_write_at(&mut *stage, offset, &data).await?;
        meta.content_digest = Some(stage.digest().await?);
        self.stage_sync(&mut *stage).await?;
        self.publish(stage, &meta).await?;
        self.put(path, &meta).await?;
        self.settle().await?;
        Ok(revision)
    }

    pub async fn truncate(
        &self,
        path: &str,
        expected_revision: Uuid,
        length: u64,
    ) -> Result<Uuid, Error> {
        let _execution = self.execute().await?;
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
        self.publish(stage, &meta).await?;
        self.put(path, &meta).await?;
        self.settle().await?;
        Ok(revision)
    }

    pub async fn append(&self, path: &str, content: &[u8]) -> Result<(), Error> {
        let _execution = self.execute().await?;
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
        self.publish(stage, &meta).await?;
        self.put(path, &meta).await?;
        self.settle().await?;
        Ok(())
    }

    pub async fn create_dir(&self, path: &str) -> Result<Entry<PeerId>, Error> {
        let _execution = self.execute().await?;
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
                self.put(path, &meta).await?;
                self.settle().await?;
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
        let _execution = self.execute().await?;
        file(path)?;
        if conflict_parent(path).is_some() {
            return Err(Error::InvalidPath);
        }
        self.require_full(path)?;
        if self.is_retired(path).await? {
            return Ok(());
        }
        if self
            .get(path)
            .await?
            .is_some_and(|meta| meta.kind == FileKind::Directory)
        {
            return Err(Error::IsDirectory);
        }
        self.batch().push(
            Write::Mark {
                key: retirement_key(path),
                value: RETIREMENT_MARKER,
            },
            false,
        );
        self.settle().await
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
        let _execution = self.execute().await?;
        self.require_full(path)?;
        let entry = self.entry(path).await?;
        if entry.meta.kind == FileKind::Directory && !self.list(path).await?.is_empty() {
            return Err(Error::DirectoryNotEmpty);
        }
        self.batch()
            .push(Write::Delete(metadata_key(path, entry.meta.kind)), true);
        self.settle().await
    }

    pub async fn rename(&self, from: &str, to: &str) -> Result<(), Error> {
        let _execution = self.execute().await?;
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
        for (source, destination, previous) in moves {
            let mut meta = previous.clone();
            if meta.kind == FileKind::Directory && meta.providers.is_empty() {
                meta.providers.insert(self.node_id.clone());
            }
            if meta.kind == FileKind::File
                && self
                    .content_store()
                    .has(meta.file_id, previous.revision)
                    .await?
            {
                meta.revision = Uuid::now_v7();
                meta.providers = BTreeSet::from([self.node_id.clone()]);
                let mut stage = self.stage(meta.file_id, meta.revision).await?;
                stage.copy_from(meta.file_id, previous.revision).await?;
                if Some(stage.digest().await?) != meta.content_digest {
                    return Err(Error::ContentIntegrity);
                }
                self.stage_sync(&mut *stage).await?;
                self.publish(stage, &meta).await?;
            }
            let value = encode_metadata(&meta)?;
            self.batch().push(
                Write::Move {
                    source: metadata_key(&source, meta.kind),
                    destination: metadata_key(&destination, meta.kind),
                    previous,
                    meta,
                    value,
                },
                true,
            );
        }
        self.settle().await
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
        value: Value,
    ) -> Result<(), Error> {
        // Even a logically vacant destination can contain an earlier move record.
        transaction
            .delete(&destination)
            .await
            .map_err(metadata_error)?;
        transaction
            .set(&destination, value, None)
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
        if self.residency(path)? != Residency::Full {
            return Err(Error::PassthroughWrite);
        }
        self.batch().require_full(path);
        Ok(())
    }

    pub(crate) async fn promotion_entries(&self, path: &str) -> Result<Vec<Entry<PeerId>>, Error> {
        let _execution = self.execute().await?;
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
                    let meta = FileMeta::directory(Uuid::now_v7(), self.node_id.clone());
                    self.put(&parent, &meta).await?;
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
        if let Err(error) = self.check_digest(file_id, revision, expected).await {
            self.owner
                .verified
                .lock()
                .expect("verified revisions lock")
                .remove(&revision_key(file_id, revision));
            return Err(error);
        }
        self.remember_verified(file_id, revision, expected);
        Ok(())
    }

    async fn check_digest(
        &self,
        file_id: Uuid,
        revision: Uuid,
        expected: [u8; 32],
    ) -> Result<(), Error> {
        let store = self.content_store();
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
            return Err(Error::ContentIntegrity);
        }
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

    async fn put(&self, path: &str, meta: &FileMeta<PeerId>) -> Result<(), Error> {
        #[cfg(test)]
        self.content_checkpoint(ContentStep::Metadata)?;
        let key = metadata_key(path, meta.kind);
        let current = self.raw(&key).await?;
        let live = current.is_some();
        let replace = self.batch().is_moved(&key).unwrap_or_else(|| {
            current
                .and_then(|value| parse_entry(&key, value, self.valid_provider).ok())
                .and_then(|record| record.moved_to)
                .is_some()
        });
        let value = encode_metadata(meta)?;
        self.batch().push(
            Write::Put {
                key,
                meta: meta.clone(),
                value,
                replace,
            },
            live,
        );
        Ok(())
    }

    /// Publishes staged bytes. The batch removes them again unless it commits.
    async fn publish(
        &self,
        mut stage: Box<dyn StagedObject>,
        meta: &FileMeta<PeerId>,
    ) -> Result<(), Error> {
        self.stage_publish(&mut *stage).await?;
        self.batch().add_stage(Stage {
            content: stage,
            file_id: meta.file_id,
            revision: meta.revision,
            digest: meta.content_digest.ok_or(Error::ContentIntegrity)?,
        });
        Ok(())
    }

    fn batch(&self) -> MutexGuard<'_, Batch<PeerId>> {
        self.batch.lock().expect("metadata batch lock")
    }

    /// Serializes this operation. A transaction fails if its pinned root revision changed.
    pub(crate) async fn execute(&self) -> Result<AsyncMutexGuard<'a, ()>, Error> {
        let execution = self.replica.owner.execution.lock().await;
        if let Some(pinned) = self.pinned
            && pinned != self.root_revision().await?
        {
            return Err(Error::StaleRevision);
        }
        Ok(execution)
    }

    #[cfg_attr(
        not(target_arch = "wasm32"),
        allow(
            clippy::unused_async,
            clippy::unused_async_trait_impl,
            reason = "the browser reads its durable revision"
        )
    )]
    async fn root_revision(&self) -> Result<u64, Error> {
        #[cfg(target_arch = "wasm32")]
        self.database()
            .refresh_commit_hints()
            .await
            .map_err(metadata_error)?;
        Ok(self
            .database()
            .change_revision()
            .unwrap_or_else(|| self.owner.commits.load(Ordering::Relaxed)))
    }

    /// Commits the writes of a single operation. A transaction commits them later.
    async fn settle(&self) -> Result<(), Error> {
        if self.pinned.is_some() {
            return Ok(());
        }
        let pending = self.batch().take();
        self.commit(pending).await
    }

    /// Commits a transaction after it checks its revision, Residency, and content again.
    async fn commit_transaction(&self) -> Result<(), Error> {
        let _execution = self.execute().await?;
        let pending = self.batch().take();
        for path in &pending.paths {
            if self.residency(path)? != Residency::Full {
                return Err(Error::PassthroughWrite);
            }
        }
        let staged: Vec<_> = pending
            .stages
            .iter()
            .map(|stage| (stage.file_id, stage.revision, stage.digest))
            .collect();
        for (file_id, revision, digest) in staged {
            if !self.content_store().has(file_id, revision).await? {
                return Err(Error::ContentUnavailable);
            }
            self.check_digest(file_id, revision, digest).await?;
        }
        self.commit(pending).await
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "commit consumes the metadata transaction"
    )]
    async fn commit(&self, pending: Pending<PeerId>) -> Result<(), Error> {
        if pending.writes.is_empty() {
            return Ok(());
        }
        let mut transaction = self
            .metadata()
            .transaction()
            .await
            .map_err(metadata_error)?;
        for write in pending.writes {
            match write {
                Write::Put {
                    key,
                    meta,
                    value,
                    replace,
                } => {
                    if replace {
                        transaction.delete(&key).await.map_err(metadata_error)?;
                    }
                    bind_local_revision(&mut transaction, &meta).await?;
                    transaction
                        .set(&key, value, None)
                        .await
                        .map_err(metadata_error)?;
                }
                Write::Move {
                    source,
                    destination,
                    previous,
                    meta,
                    value,
                } => {
                    self.move_entry(
                        &mut transaction,
                        &source,
                        destination,
                        previous,
                        &meta,
                        value,
                    )
                    .await?;
                }
                Write::Mark { key, value } => transaction
                    .set(&key, value, None)
                    .await
                    .map_err(metadata_error)?,
                Write::Delete(key) => transaction.delete(&key).await.map_err(metadata_error)?,
            }
        }
        transaction.commit().await.map_err(metadata_error)?;
        for mut stage in pending.stages {
            stage.content.commit();
            self.remember_verified(stage.file_id, stage.revision, stage.digest);
        }
        self.owner.commits.fetch_add(1, Ordering::Relaxed);
        let _ = self.changes.send(());
        Ok(())
    }

    /// Reads a stored value. Writes of this batch hide the committed value.
    pub(crate) async fn raw(&self, key: &str) -> Result<Option<Value>, Error> {
        let written = self.batch().get(key);
        if let Some(written) = written {
            return Ok(written.value);
        }
        self.metadata().get(key).await.map_err(metadata_error)
    }

    pub(crate) async fn is_retired(&self, path: &str) -> Result<bool, Error> {
        retirement(path, self.raw(&retirement_key(path)).await?.as_ref())
    }
}

// A separate key gives retirement precedence without dropping late file history.
pub const RETIREMENT_PREFIX: &str = "/retired/";
pub const RETIREMENT_MARKER: Value = Value::Bool(true);

fn retirement_key(path: &str) -> String {
    format!("{RETIREMENT_PREFIX}{path}")
}

fn retirement(path: &str, value: Option<&Value>) -> Result<bool, Error> {
    match value {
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
    use super::{Error, FileMeta, Uuid, Value, decode_metadata, encode_metadata};

    #[test]
    fn metadata_codec_writes_blob_json_and_rejects_alternate_json() {
        let meta = FileMeta::file(Uuid::now_v7(), 1_u8);
        let expected = serde_json::to_value(&meta).expect("metadata JSON");
        let encoded = encode_metadata(&meta).expect("encode metadata");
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
