use std::{
    collections::BTreeMap,
    fmt::{self, Debug},
    fs, io,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex as StdMutex},
};

use file_system::{
    CatalogEntry, FileSystem, FileSystemCatalog, FileSystemId, FileSystemReadiness,
    FileSystemResource, OpenRequest, Residency,
};
use of_model::{
    id::Id,
    storage::{
        namespace::StorageNamespace,
        resource_catalog::{ResourceCatalog, ResourceIdentity, ResourceKind},
    },
};
use ofdb_kv::{
    Database as KvDatabase, SharedHost as KvSharedHost, Value as KvValue, history::KvHeads,
};
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::{Mutex, OwnedMutexGuard, watch};

use crate::{
    ResourceOwner,
    local_copy::{CopyScope, LocalCopyPolicy},
    persistence::{error, run},
    replica_root::ReplicaRoot,
};

type StorageNamespaceId = ResourceOwner;

pub const CONTENT_UNAVAILABLE_PREFIX: &str = "content unavailable:";

pub(crate) type ContentReader = Arc<
    dyn Fn(
            String,
            Id,
            FileSystemId,
            OpenRequest,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send>>
        + Send
        + Sync,
>;

type ContentMaterializer<PeerId> = Arc<
    dyn Fn(
            String,
            Id,
            FileSystemId,
            Arc<ScopedFileSystem<PeerId>>,
        ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>>
        + Send
        + Sync,
>;

pub type ScopedFileSystem<PeerId> = FileSystem<PeerId>;
type ScopedResources<PeerId> =
    BTreeMap<(StorageNamespaceId, FileSystemId), Arc<ScopedFileSystem<PeerId>>>;
type ResidencyUpdates = BTreeMap<(StorageNamespaceId, FileSystemId), Arc<Mutex<()>>>;

pub struct ScopedFileSystemRuntime<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    changes: watch::Sender<()>,
    root: PathBuf,
    replica_root: ReplicaRoot,
    shared: Option<KvSharedHost>,
    identity_index: ofdb_kv::Client,
    local_peer: PeerId,
    pub(crate) local_copies: Arc<LocalCopyPolicy>,
    pub(crate) content_reader: Arc<StdMutex<Option<ContentReader>>>,
    content_materializer: Arc<StdMutex<Option<ContentMaterializer<PeerId>>>>,

    catalogs: StdMutex<BTreeMap<StorageNamespaceId, Arc<FileSystemCatalog>>>,
    resources: Mutex<ScopedResources<PeerId>>,
    residency_updates: StdMutex<ResidencyUpdates>,
}

impl<PeerId> Debug for ScopedFileSystemRuntime<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScopedFileSystemRuntime")
            .finish_non_exhaustive()
    }
}

impl<PeerId> ScopedFileSystemRuntime<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    /// Opens a standalone filesystem runtime.
    ///
    /// # Errors
    ///
    /// Returns an error if the catalog directory or Device Replica root is unavailable.
    pub fn new(root: PathBuf, replica_root: &Path, local_peer: PeerId) -> io::Result<Self> {
        Self::build(root, replica_root, local_peer, None)
    }

    /// Opens a filesystem runtime in a shared Storage host.
    ///
    /// # Errors
    ///
    /// Returns an error if the copy policy or Device Replica root is unavailable.
    pub fn with_shared(
        storage: KvSharedHost,
        replica_root: &Path,
        local_peer: PeerId,
    ) -> io::Result<Self> {
        Self::build(PathBuf::new(), replica_root, local_peer, Some(storage))
    }

    fn build(
        root: PathBuf,
        replica_root: &Path,
        local_peer: PeerId,
        shared: Option<KvSharedHost>,
    ) -> io::Result<Self> {
        let replica_root = ReplicaRoot::open(replica_root)?;
        let local_copies = if let Some(storage) = &shared {
            LocalCopyPolicy::with_store(
                KvDatabase::open_shared(storage, "storage-filesystem-copy-policy")
                    .map_err(error)?
                    .client(),
            )
        } else {
            fs::create_dir_all(&root)?;
            LocalCopyPolicy::new(root.join("filesystem-local-copies.json"))
        };
        let identity_index = shared
            .as_ref()
            .map_or_else(
                || KvDatabase::open(root.join("filesystem-identities.redb")),
                |storage| KvDatabase::open_shared(storage, "storage-filesystem-identities"),
            )
            .map_err(error)?
            .client();
        let runtime = Self {
            changes: watch::channel(()).0,
            root,
            replica_root,
            shared,
            identity_index,
            local_peer,
            local_copies: Arc::new(local_copies),
            content_reader: Arc::new(StdMutex::new(None)),
            content_materializer: Arc::new(StdMutex::new(None)),
            catalogs: StdMutex::new(BTreeMap::new()),
            resources: Mutex::new(BTreeMap::new()),
            residency_updates: StdMutex::new(BTreeMap::new()),
        };
        Ok(runtime)
    }

    /// Enumerates published filesystem identities, including tombstones.
    ///
    /// # Errors
    /// Returns an error if the identity index or a catalog cannot be read.
    pub async fn identities(&self) -> io::Result<Vec<(ResourceOwner, Id)>> {
        let mut resources = Vec::new();
        for (key, _) in self.identity_index.scan_all().await.map_err(error)? {
            let id = FileSystemId::parse(&key).map_err(error)?;
            if let Some(owner) = self.owner_scope(id).await? {
                resources.push((owner, id.as_uuid()));
            }
        }
        Ok(resources)
    }

    /// Finds the owner of a filesystem identity, including tombstones.
    ///
    /// # Errors
    /// Returns an error if the index or the owner catalog cannot be read.
    pub async fn owner_scope(
        &self,
        resource_id: FileSystemId,
    ) -> io::Result<Option<ResourceOwner>> {
        let Some(value) = self
            .identity_index
            .get(&resource_id.as_uuid().to_string())
            .await
            .map_err(error)?
        else {
            return Ok(None);
        };
        let KvValue::Blob(bytes) = value else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid filesystem identity record",
            ));
        };
        let owner = serde_json::from_slice(&bytes)?;
        // A failed registration can leave a reserved identity without a catalog entry.
        Ok(self
            .catalog(&owner)
            .map_err(error)?
            .entry(resource_id)
            .await
            .map_err(error)?
            .map(|_| owner))
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "commit consumes the transaction"
    )]
    async fn index_owner(
        &self,
        owner: &ResourceOwner,
        resource_id: FileSystemId,
    ) -> io::Result<()> {
        let key = resource_id.as_uuid().to_string();
        let value = KvValue::Blob(serde_json::to_vec(owner)?);
        let mut transaction = self.identity_index.transaction().await.map_err(error)?;
        if let Some(existing) = transaction.get(&key).await.map_err(error)? {
            return if existing == value {
                Ok(())
            } else {
                Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "filesystem identity has a different owner",
                ))
            };
        }
        transaction.set(&key, value, None).await.map_err(error)?;
        transaction.commit().await.map_err(error)
    }

    fn namespace_name(id: &StorageNamespaceId) -> String {
        format!(
            "storage-filesystem:{}",
            Id::new_v5(&id.application_id, id.user_sub.as_bytes())
        )
    }

    pub fn catalog_changes(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }

    /// Installs the authorized Passthrough content reader for an exact revision.
    ///
    /// # Errors
    ///
    /// Returns an error if the content reader lock is poisoned.
    pub fn set_content_reader<F, U>(&self, reader: F) -> Result<(), String>
    where
        F: Fn(String, Id, FileSystemId, OpenRequest) -> U + Send + Sync + 'static,
        U: Future<Output = Result<Vec<u8>, String>> + Send + 'static,
    {
        *self
            .content_reader
            .lock()
            .map_err(|_error| "content reader lock poisoned".to_owned())? =
            Some(Arc::new(move |owner, app, id, path| {
                Box::pin(reader(owner, app, id, path))
            }));
        Ok(())
    }

    /// Installs the authorized content materializer used when promoting a Replica to Full.
    ///
    /// # Errors
    ///
    /// Returns an error if the content materializer lock is poisoned.
    pub fn set_content_materializer<F, U>(&self, materializer: F) -> Result<(), String>
    where
        F: Fn(String, Id, FileSystemId, Arc<ScopedFileSystem<PeerId>>) -> U + Send + Sync + 'static,
        U: Future<Output = Result<(), String>> + Send + 'static,
    {
        *self
            .content_materializer
            .lock()
            .map_err(|_error| "content materializer lock poisoned".to_owned())? =
            Some(Arc::new(move |owner, app, id, filesystem| {
                Box::pin(materializer(owner, app, id, filesystem))
            }));
        Ok(())
    }

    /// Creates a filesystem Resource in `scope`.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace or catalog rejects the creation.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on the caller's namespace type; preserve the public API"
    )]
    pub async fn create_resource<S: StorageNamespace>(
        &self,
        scope: &S,
        name: Option<String>,
    ) -> Result<FileSystemResource, String> {
        let id = storage_namespace_id(scope)?;
        let _resources = self.resources.lock().await;
        self.create_resource_locked(&id, name).await
    }

    /// Returns the only live Resource with this exact name, or creates one.
    ///
    /// # Errors
    ///
    /// Returns `InvalidInput` for an empty name, `AlreadyExists` for an ambiguous name,
    /// or an error if the namespace or catalog is unavailable.
    pub async fn ensure_resource_by_name<S: StorageNamespace + Sync>(
        &self,
        scope: &S,
        name: String,
    ) -> io::Result<FileSystemResource> {
        if name.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "empty filesystem name",
            ));
        }
        let id = storage_namespace_id(scope).map_err(error)?;
        let _resources = self.resources.lock().await;
        let mut matches = self
            .catalog(&id)
            .map_err(error)?
            .list()
            .await
            .map_err(error)?
            .into_iter()
            .filter(|resource| resource.name.as_deref() == Some(name.as_str()));
        if let Some(resource) = matches.next() {
            if matches.next().is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "ambiguous filesystem name",
                ));
            }
            return Ok(resource);
        }
        self.create_resource_locked(&id, Some(name))
            .await
            .map_err(error)
    }

    async fn create_resource_locked(
        &self,
        id: &StorageNamespaceId,
        name: Option<String>,
    ) -> Result<FileSystemResource, String> {
        let resource = FileSystemResource {
            id: FileSystemId::new(),
            name,
        };
        self.replica_path(id, resource.id)?;
        self.local_copies
            .set_filesystem_ready(id, resource.id.as_uuid(), false)
            .map_err(|error| error.to_string())?;
        self.index_owner(id, resource.id)
            .await
            .map_err(|error| error.to_string())?;
        self.catalog(id)?
            .import_snapshot(&[CatalogEntry {
                resource: resource.clone(),
                deleted: false,
                revision: 0,
            }])
            .await
            .map_err(|error| error.to_string())?;
        self.changes.send_replace(());
        Ok(resource)
    }

    /// Lists filesystem Resources in `scope`.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog cannot be read.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on the caller's namespace type; preserve the public API"
    )]
    pub async fn list_resources<S: StorageNamespace>(
        &self,
        scope: &S,
    ) -> Result<Vec<FileSystemResource>, String> {
        let id = storage_namespace_id(scope)?;
        self.catalog(&id)?
            .list()
            .await
            .map_err(|error| error.to_string())
    }

    /// Lists a registered filesystem catalog without registering or creating its namespace.
    ///
    /// # Errors
    /// Returns an error if the namespace registry or catalog cannot be read.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on the caller's namespace type; preserve the public API"
    )]
    /// Lists all registered filesystem resources for a scope.
    ///
    /// # Panics
    /// Panics if the filesystem catalog lock is poisoned.
    pub async fn list_registered_resources<S: StorageNamespace + Sync>(
        &self,
        scope: &S,
    ) -> Result<Vec<FileSystemResource>, String> {
        let id = storage_namespace_id(scope)?;
        let cached = self
            .catalogs
            .lock()
            .expect("filesystem catalog lock poisoned")
            .get(&id)
            .cloned();
        if let Some(catalog) = cached {
            return catalog.list().await.map_err(|error| error.to_string());
        }
        let catalog = if let Some(storage) = &self.shared {
            let name = Self::namespace_name(&id);
            let registry = KvDatabase::open_shared(storage, "storage-filesystem-namespaces")
                .map_err(|error| error.to_string())?
                .client();
            let key = format!("namespace:{name}");
            let registered = run(async { registry.get(&key).await.map_err(error) })
                .map_err(|error| error.to_string())?;
            if registered.is_none() {
                return Ok(Vec::new());
            }
            FileSystemCatalog::open_shared(storage, &name)
        } else {
            let root = namespace_root(&self.root, &id);
            if !root.join("catalog.redb").is_file() {
                return Ok(Vec::new());
            }
            FileSystemCatalog::open_metadata(root)
        }
        .map_err(|error| error.to_string())?;
        catalog.list().await.map_err(|error| error.to_string())
    }

    /// Deletes a filesystem Resource and evicts its open handle.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog update fails.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on the caller's namespace type; preserve the public API"
    )]
    pub async fn delete_resource<S: StorageNamespace>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
    ) -> Result<bool, String> {
        let id = storage_namespace_id(scope)?;
        let mut resources = self.resources.lock().await;
        match self.catalog(&id)?.delete(resource_id).await {
            Ok(()) => {
                resources.remove(&(id, resource_id));
                drop(resources);
                self.changes.send_replace(());
                Ok(true)
            }
            Err(file_system::Error::NotFound) => Ok(false),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Applies a deletion Tombstone and evicts the open handle.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog update fails.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on the caller's namespace type; preserve the public API"
    )]
    pub async fn apply_deletion_tombstone<S: StorageNamespace>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
    ) -> Result<(), String> {
        let id = storage_namespace_id(scope)?;
        let mut resources = self.resources.lock().await;
        let deleted = self.is_tombstoned(scope, resource_id).await?;
        self.index_owner(&id, resource_id)
            .await
            .map_err(|error| error.to_string())?;
        self.catalog(&id)?
            .apply_tombstone(resource_id)
            .await
            .map_err(|error| error.to_string())?;
        resources.remove(&(id, resource_id));
        drop(resources);
        if !deleted {
            self.changes.send_replace(());
        }
        Ok(())
    }

    /// Returns whether a filesystem Resource has a deletion Tombstone.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog cannot be read.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on the caller's namespace type; preserve the public API"
    )]
    pub async fn is_tombstoned<S: StorageNamespace>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
    ) -> Result<bool, String> {
        let id = storage_namespace_id(scope)?;
        Ok(self
            .catalog(&id)?
            .entry(resource_id)
            .await
            .map_err(|error| error.to_string())?
            .is_some_and(|entry| entry.deleted))
    }

    /// Checks that a local filesystem copy is available.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or local copy cleanup is incomplete.
    pub fn require_local_copy<S: StorageNamespace>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
    ) -> Result<(), String> {
        let namespace = storage_namespace_id(scope)?;
        self.replica_path(&namespace, resource_id)?;
        self.local_copies
            .require_available(scope, resource_id.as_uuid())
            .map_err(|error| error.to_string())
    }

    /// Whether this Node keeps data of a File System. A Tombstone alone is not data.
    ///
    /// # Errors
    ///
    /// Returns an error if the catalog or the local copy cannot be inspected.
    pub async fn holds_copy<S: StorageNamespace + Sync>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
    ) -> Result<bool, String> {
        Ok(match self.catalog_entry(scope, resource_id).await? {
            None => false,
            Some(entry) if entry.deleted => self
                .replica_path(&storage_namespace_id(scope)?, resource_id)?
                .is_dir(),
            Some(_) => true,
        })
    }

    /// Opens the files that this Node keeps, also after a deletion. Creates nothing.
    async fn open_retained(
        &self,
        id: &StorageNamespaceId,
        resource_id: FileSystemId,
    ) -> Result<Option<Arc<ScopedFileSystem<PeerId>>>, String> {
        let resources = self.resources.lock().await;
        self.local_copies
            .require_available(id, resource_id.as_uuid())
            .map_err(|error| error.to_string())?;
        if let Some(cached) = resources.get(&(id.clone(), resource_id)) {
            return Ok(Some(Arc::clone(cached)));
        }
        let ready = self
            .local_copies
            .filesystem_ready(id, resource_id.as_uuid())
            .map_err(|error| error.to_string())?;
        let path = self.replica_path(id, resource_id)?;
        if ready != Some(true) || !path.is_dir() {
            return Ok(None);
        }
        let residency = if self
            .local_copies
            .passthrough(id, resource_id.as_uuid())
            .map_err(|error| error.to_string())?
        {
            Residency::Passthrough
        } else {
            Residency::Full
        };
        let file_system =
            FileSystem::open_existing_with_residency(path, self.local_peer.clone(), residency)
                .await
                .map_err(|error| error.to_string())?;
        drop(resources);
        Ok(Some(Arc::new(file_system)))
    }

    /// Returns whether this Node already holds every metadata change up to `heads`.
    ///
    /// # Errors
    ///
    /// Returns an error if the local copy is fenced or cannot be read.
    pub async fn contains_history<S: StorageNamespace + Sync>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
        heads: &[KvHeads],
    ) -> Result<bool, String> {
        let id = storage_namespace_id(scope)?;
        match self.open_retained(&id, resource_id).await? {
            Some(file_system) => file_system
                .contains_history(heads)
                .await
                .map_err(|error| error.to_string()),
            None => Ok(false),
        }
    }

    /// Checks that this Node holds `entry` and the verified content of every current file.
    /// The content stays here while the returned value lives: a change of Residency waits.
    ///
    /// # Errors
    ///
    /// Returns an error if the local copy is fenced or its content is not valid.
    pub async fn hold_content<S: StorageNamespace + Sync>(
        &self,
        scope: &S,
        entry: &CatalogEntry,
    ) -> Result<Option<OwnedMutexGuard<()>>, String> {
        let id = storage_namespace_id(scope)?;
        let resource_id = entry.resource.id;
        let hold = self.residency_update(&id, resource_id)?.lock_owned().await;
        let named = self
            .catalog_entry(scope, resource_id)
            .await?
            .is_some_and(|known| {
                known.deleted
                    || (known.revision, &known.resource.name)
                        >= (entry.revision, &entry.resource.name)
            });
        let Some(file_system) = self.open_retained(&id, resource_id).await? else {
            return Ok(None);
        };
        let readiness = file_system
            .inspect_offline_readiness()
            .await
            .map_err(|error| error.to_string())?;
        let holds = named
            && matches!(
                readiness,
                FileSystemReadiness::AvailableOffline | FileSystemReadiness::Empty
            );
        Ok(holds.then_some(hold))
    }

    /// Retires the local copy if it is still exactly `confirmed`, or, for `None`, if the
    /// Resource has a Tombstone. `permit` runs when no other owner can write, and its output
    /// lives until the decision is durable. `remove_retired_copies` removes the files.
    /// This records no Tombstone.
    ///
    /// # Errors
    ///
    /// Returns an error if the copy is unavailable or the decision cannot be saved.
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the exclusive access must live until the retirement is durable"
    )]
    pub async fn retire_copy<S: StorageNamespace + Sync, P: Send>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
        confirmed: Option<(&CatalogEntry, &[KvHeads])>,
        permit: impl Future<Output = Option<P>> + Send,
    ) -> Result<bool, String> {
        let id = storage_namespace_id(scope)?;
        let file_system = match confirmed {
            Some(_) => match self.open_retained(&id, resource_id).await? {
                Some(file_system) => Some(file_system),
                None => return Ok(false),
            },
            None => None,
        };
        let mut resources = self.resources.lock().await;
        let entry = self.catalog_entry(scope, resource_id).await?;
        let history = match (&file_system, confirmed) {
            (Some(file_system), Some((confirmed, heads))) => {
                let history = file_system
                    .exclusive_history()
                    .await
                    .map_err(|error| error.to_string())?;
                if entry.as_ref() != Some(confirmed)
                    || history.heads().await.map_err(|error| error.to_string())? != heads
                {
                    return Ok(false);
                }
                Some(history)
            }
            _ if entry.is_some_and(|entry| entry.deleted) => None,
            _ => return Ok(false),
        };
        let Some(_permit) = permit.await else {
            return Ok(false);
        };
        self.local_copies
            .retire(&id, resource_id.as_uuid())
            .map_err(|error| error.to_string())?;
        if let Some(history) = history {
            history.retire();
        }
        resources.remove(&(id, resource_id));
        drop(resources);
        Ok(true)
    }

    /// Removes every retired copy. An interrupted removal continues here.
    ///
    /// # Errors
    ///
    /// Returns the last error after it tried every copy.
    pub async fn remove_retired_copies(&self) -> Result<(), String> {
        let mut result = Ok(());
        let pending = self
            .local_copies
            .pending()
            .map_err(|error| error.to_string())?;
        for (owner, app, id) in pending {
            let removed = self.remove_retired_copy(&CopyScope(owner, app), id).await;
            result = removed.and(result);
        }
        result
    }

    async fn remove_retired_copy(&self, scope: &CopyScope, id: Id) -> Result<(), String> {
        let namespace = storage_namespace_id(scope)?;
        let resource_id =
            FileSystemId::parse(&id.to_string()).map_err(|error| error.to_string())?;
        let mut resources = self.resources.lock().await;
        let path = self.replica_path(&namespace, resource_id)?;
        let ready = self
            .local_copies
            .filesystem_ready(scope, id)
            .map_err(|error| error.to_string())?;
        if ready.is_some() && path.parent().is_some_and(Path::is_dir) {
            FileSystem::<PeerId>::remove_replica(path)
                .await
                .map_err(|error| error.to_string())?;
        }
        resources.remove(&(namespace.clone(), resource_id));
        if !self.is_tombstoned(scope, resource_id).await? {
            // The index comes last, because it is how this Node finds the catalog entry.
            self.catalog(&namespace)?
                .forget(resource_id)
                .await
                .map_err(|error| error.to_string())?;
            self.identity_index
                .delete(&id.to_string())
                .await
                .map_err(|error| error.to_string())?;
        }
        self.local_copies
            .complete(scope, id)
            .map_err(|error| error.to_string())?;
        drop(resources);
        self.changes.send_replace(());
        Ok(())
    }

    /// Reads the exact Resource catalog entry for authorized replica exchange.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid namespace or catalog failure.
    pub async fn catalog_entry<S: StorageNamespace + Sync>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
    ) -> Result<Option<CatalogEntry>, String> {
        self.catalog(&storage_namespace_id(scope)?)?
            .entry(resource_id)
            .await
            .map_err(|error| error.to_string())
    }

    /// Merges a live catalog entry for an already registered, selected Resource.
    ///
    /// # Errors
    ///
    /// Returns an error for a mismatched identity, unavailable local copy, or catalog failure.
    pub async fn merge_live_catalog_entry<S: StorageNamespace + Sync>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
        entry: CatalogEntry,
    ) -> Result<(), String> {
        if entry.deleted || entry.resource.id != resource_id {
            return Err("unexpected filesystem catalog entry".into());
        }
        let _resources = self.resources.lock().await;
        self.require_local_copy(scope, resource_id)?;
        let catalog = self.catalog(&storage_namespace_id(scope)?)?;
        let current = catalog
            .entry(resource_id)
            .await
            .map_err(|error| error.to_string())?;
        if current.is_some_and(|current| {
            !current.deleted
                && (entry.revision, &entry.resource.name)
                    > (current.revision, &current.resource.name)
        }) {
            catalog
                .import_snapshot(&[entry])
                .await
                .map_err(|error| error.to_string())?;
            self.changes.send_replace(());
        }
        Ok(())
    }

    /// Registers a selected filesystem Resource without reviving a Tombstone.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace, selection, or catalog is invalid or cannot be updated.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on the caller's namespace type; preserve the public API"
    )]
    pub async fn register_selected_resource<S: StorageNamespace>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
    ) -> Result<(), String> {
        let _resources = self.resources.lock().await;
        self.require_local_copy(scope, resource_id)?;
        let id = storage_namespace_id(scope)?;
        self.index_owner(&id, resource_id)
            .await
            .map_err(|error| error.to_string())?;
        let catalog = self.catalog(&id)?;
        if let Some(entry) = catalog
            .snapshot()
            .await
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|entry| entry.resource.id == resource_id)
        {
            return if entry.deleted {
                Err("selected filesystem has a local deletion tombstone".into())
            } else {
                Ok(())
            };
        }
        self.local_copies
            .set_filesystem_ready(scope, resource_id.as_uuid(), false)
            .map_err(|error| error.to_string())?;
        catalog
            .import_snapshot(&[CatalogEntry {
                resource: FileSystemResource {
                    id: resource_id,
                    name: None,
                },
                deleted: false,
                revision: 0,
            }])
            .await
            .map_err(|error| error.to_string())?;
        self.changes.send_replace(());
        Ok(())
    }

    /// Sets Resource Residency without an additional authorization callback.
    ///
    /// # Errors
    ///
    /// Returns an error if the Resource is unavailable or the Residency update fails.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on the caller's namespace type; preserve the public API"
    )]
    pub async fn set_resource_residency<S: StorageNamespace + Sync>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
        residency: Residency,
    ) -> Result<(), String> {
        self.set_resource_residency_checked(scope, resource_id, residency, || async {
            Ok::<(), String>(())
        })
        .await
    }

    /// Sets Resource Residency after running the current authorization check.
    ///
    /// # Errors
    ///
    /// Returns an error if opening, authorization, or the Residency update fails.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on namespace and callback types; preserve the public API"
    )]
    pub async fn set_resource_residency_checked<S, F, U, E>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
        residency: Residency,
        mut check: F,
    ) -> Result<(), E>
    where
        S: StorageNamespace + Sync,
        F: FnMut() -> U,
        U: Future<Output = Result<(), E>>,
        E: From<String>,
    {
        let key = (storage_namespace_id(scope).map_err(E::from)?, resource_id);
        let update = self
            .residency_update(&key.0, resource_id)
            .map_err(E::from)?;
        let _update = update.lock().await;
        let generation = self
            .local_copies
            .generation(scope, resource_id.as_uuid())
            .map_err(|error| E::from(error.to_string()))?;
        check().await?;
        self.local_copies
            .require_generation(scope, resource_id.as_uuid(), generation)
            .map_err(|error| E::from(error.to_string()))?;
        let filesystem = self
            .open_resource(scope, resource_id)
            .await
            .map_err(E::from)?;
        if residency == Residency::Full
            && filesystem
                .needs_content_materialization("")
                .await
                .map_err(|error| E::from(error.to_string()))?
        {
            let materializer = self
                .content_materializer
                .lock()
                .map_err(|_error| E::from("content materializer lock poisoned".to_owned()))?
                .clone()
                .ok_or_else(|| {
                    E::from(format!(
                        "{CONTENT_UNAVAILABLE_PREFIX} no content materializer is configured"
                    ))
                })?;
            materializer(
                key.0.user_sub.clone(),
                key.0.application_id,
                resource_id,
                Arc::clone(&filesystem),
            )
            .await
            .map_err(|error| E::from(format!("{CONTENT_UNAVAILABLE_PREFIX} {error}")))?;
            check().await?;
        }
        let resources = self.resources.lock().await;
        self.local_copies
            .require_generation(scope, resource_id.as_uuid(), generation)
            .map_err(|error| E::from(error.to_string()))?;
        if !resources
            .get(&key)
            .is_some_and(|cached| Arc::ptr_eq(cached, &filesystem))
        {
            return Err(E::from("filesystem Replica was retired".to_owned()));
        }
        filesystem
            .set_residency_with_policy("", residency, || {
                self.local_copies
                    .set_passthrough(
                        scope,
                        resource_id.as_uuid(),
                        residency == Residency::Passthrough,
                    )
                    .map_err(file_system::Error::from)
            })
            .await
            .map_err(|error| match error {
                file_system::Error::ContentUnavailable => {
                    E::from(format!("{CONTENT_UNAVAILABLE_PREFIX} {error}"))
                }
                other => E::from(other.to_string()),
            })?;
        drop(resources);
        Ok(())
    }

    fn residency_update(
        &self,
        id: &StorageNamespaceId,
        resource_id: FileSystemId,
    ) -> Result<Arc<Mutex<()>>, String> {
        Ok(Arc::clone(
            self.residency_updates
                .lock()
                .map_err(|_error| "residency update locks poisoned".to_owned())?
                .entry((id.clone(), resource_id))
                .or_default(),
        ))
    }

    /// Opens a retained filesystem Replica without creating a copy.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace, local copy metadata, or Replica cannot be read.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on the caller's namespace type; preserve the public API"
    )]
    pub async fn open_existing_resource<S: StorageNamespace + Sync>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
    ) -> Result<Option<Arc<ScopedFileSystem<PeerId>>>, String> {
        let id = storage_namespace_id(scope)?;
        let resources = self.resources.lock().await;
        if self
            .local_copies
            .require_available(scope, resource_id.as_uuid())
            .is_err()
        {
            return Ok(None);
        }
        if !self
            .list_registered_resources(scope)
            .await?
            .iter()
            .any(|resource| resource.id == resource_id)
        {
            return Ok(None);
        }
        if let Some(cached) = resources.get(&(id.clone(), resource_id)) {
            cached.residency("").map_err(|error| error.to_string())?;
            return Ok(Some(Arc::clone(cached)));
        }
        let ready = self
            .local_copies
            .filesystem_ready(scope, resource_id.as_uuid())
            .map_err(|error| error.to_string())?;
        if ready != Some(true) {
            return Ok(None);
        }
        let path = self.replica_path(&id, resource_id)?;
        if !path.is_dir() {
            return Ok(None);
        }
        let passthrough = self
            .local_copies
            .passthrough(scope, resource_id.as_uuid())
            .map_err(|error| error.to_string())?;
        let file_system = if passthrough {
            FileSystem::open_existing(path, self.local_peer.clone()).await
        } else {
            FileSystem::open_existing_with_residency(path, self.local_peer.clone(), Residency::Full)
                .await
        }
        .map_err(|error| error.to_string())?;
        drop(resources);
        Ok(Some(Arc::new(file_system)))
    }

    /// Opens a local filesystem Resource and applies its retained Residency.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace, local copy, catalog, or filesystem is invalid or unavailable.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on the caller's namespace type; preserve the public API"
    )]
    pub async fn open_resource<S: StorageNamespace>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
    ) -> Result<Arc<ScopedFileSystem<PeerId>>, String> {
        let id = storage_namespace_id(scope)?;
        let mut resources = self.resources.lock().await;
        self.local_copies
            .require_available(scope, resource_id.as_uuid())
            .map_err(|error| error.to_string())?;
        let path = self.replica_path(&id, resource_id)?;
        if !self
            .catalog(&id)?
            .list()
            .await
            .map_err(|error| error.to_string())?
            .iter()
            .any(|resource| resource.id == resource_id)
        {
            return Err("unknown filesystem identity".to_owned());
        }
        if let Some(cached) = resources.get(&(id.clone(), resource_id)) {
            cached.residency("").map_err(|error| error.to_string())?;
            return Ok(Arc::clone(cached));
        }
        let ready = self
            .local_copies
            .filesystem_ready(scope, resource_id.as_uuid())
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "filesystem Replica is unavailable".to_owned())?;
        let residency = if self
            .local_copies
            .passthrough(scope, resource_id.as_uuid())
            .map_err(|error| error.to_string())?
        {
            Residency::Passthrough
        } else {
            Residency::Full
        };
        let file_system = if ready {
            FileSystem::open_existing_with_residency(path, self.local_peer.clone(), residency).await
        } else {
            create_replica_parents(self.replica_root.path(), &path)
                .map_err(|error| error.to_string())?;
            FileSystem::open_replica(path, self.local_peer.clone()).await
        }
        .map_err(|error| error.to_string())?;
        let file_system = Arc::new(file_system);
        if !ready {
            file_system
                .set_residency("", residency)
                .await
                .map_err(|error| error.to_string())?;
            self.local_copies
                .set_filesystem_ready(scope, resource_id.as_uuid(), true)
                .map_err(|error| error.to_string())?;
        }
        resources.insert((id, resource_id), Arc::clone(&file_system));
        drop(resources);
        self.changes.send_replace(());
        Ok(file_system)
    }

    fn replica_path(
        &self,
        namespace: &StorageNamespaceId,
        resource_id: FileSystemId,
    ) -> Result<PathBuf, String> {
        self.replica_root
            .require_available()
            .map_err(|error| error.to_string())?;
        let mut path = self.replica_root.path().to_owned();
        for component in [
            "databases",
            &namespace.user_sub,
            &namespace.application_id.to_string(),
            &format!("{}.fs", resource_id.as_uuid()),
        ] {
            path.push(component);
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.is_dir() => {}
                Ok(_) => {
                    return Err(
                        "filesystem Replica path must be a directory without symlinks".into(),
                    );
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        Ok(path)
    }

    fn catalog(&self, id: &StorageNamespaceId) -> Result<Arc<FileSystemCatalog>, String> {
        let mut catalogs = self
            .catalogs
            .lock()
            .expect("filesystem catalog lock poisoned");
        if let Some(catalog) = catalogs.get(id) {
            let catalog = Arc::clone(catalog);
            drop(catalogs);
            return Ok(catalog);
        }
        let catalog = Arc::new(
            match &self.shared {
                Some(storage) => {
                    let name = Self::namespace_name(id);
                    let registry =
                        KvDatabase::open_shared(storage, "storage-filesystem-namespaces")
                            .map_err(|error| error.to_string())?
                            .client();
                    run(async {
                        let key = format!("namespace:{name}");
                        if registry.get(&key).await.map_err(error)?.is_none() {
                            let value = serde_json::to_vec(id).map_err(io::Error::other)?;
                            registry
                                .set(&key, KvValue::Blob(value), None)
                                .await
                                .map_err(error)?;
                        }
                        Ok(())
                    })
                    .map_err(|error| error.to_string())?;
                    FileSystemCatalog::open_shared(storage, &name)
                }
                None => FileSystemCatalog::open_metadata(namespace_root(&self.root, id)),
            }
            .map_err(|error| error.to_string())?,
        );
        catalogs.insert(id.clone(), Arc::clone(&catalog));
        drop(catalogs);
        Ok(catalog)
    }
}

impl<PeerId> ResourceCatalog for ScopedFileSystemRuntime<PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    #[allow(
        clippy::future_not_send,
        reason = "ResourceCatalog does not require Send futures"
    )]
    async fn contains(
        &self,
        namespace: &dyn StorageNamespace,
        resource: &ResourceIdentity,
    ) -> Result<bool, String> {
        if resource.kind != ResourceKind::FileSystem {
            return Ok(false);
        }
        let Ok(resource_id) = FileSystemId::parse(&resource.id) else {
            return Ok(false);
        };
        let id = storage_namespace_id(&NamespaceRef(namespace))?;
        Ok(self
            .catalog(&id)?
            .list()
            .await
            .map_err(|error| error.to_string())?
            .iter()
            .any(|entry| entry.id == resource_id))
    }
}

struct NamespaceRef<'a>(&'a dyn StorageNamespace);

impl StorageNamespace for NamespaceRef<'_> {
    fn user_sub(&self) -> &str {
        self.0.user_sub()
    }

    fn application_id(&self) -> Id {
        self.0.application_id()
    }
}

fn create_replica_parents(root: &Path, path: &Path) -> io::Result<()> {
    let parent = path.parent().expect("Replica parent");
    let relative = parent
        .strip_prefix(root)
        .expect("path under Device Replica root");
    let mut current = root.to_owned();
    for component in relative {
        if current.canonicalize()? != current {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "symlink in Replica path",
            ));
        }
        current.push(component);
        match fs::create_dir(&current) {
            Ok(()) => {}
            Err(error)
                if error.kind() == io::ErrorKind::AlreadyExists
                    && fs::symlink_metadata(&current)?.is_dir() => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn namespace_root(root: &Path, id: &StorageNamespaceId) -> PathBuf {
    root.join("filesystems")
        .join(&id.user_sub)
        .join(id.application_id.to_string())
}

fn storage_namespace_id(scope: &impl StorageNamespace) -> Result<StorageNamespaceId, String> {
    let user_sub = scope.user_sub();
    if user_sub.is_empty()
        || matches!(user_sub, "." | "..")
        || !user_sub
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err("invalid user subject".to_owned());
    }
    if scope.application_id().is_nil() {
        return Err("invalid application id".to_owned());
    }
    Ok(StorageNamespaceId {
        user_sub: user_sub.to_owned(),
        application_id: scope.application_id(),
    })
}

#[cfg(test)]
mod tests {
    use std::{
        env, fs, io,
        path::{Path, PathBuf},
        process, slice,
    };

    use db::adapters::EmbeddedDatabase;
    use of_model::{
        id::Id,
        storage::{
            contract::request::StorageRequest,
            namespace::StorageNamespace,
            resource_catalog::{ResourceCatalog, ResourceIdentity, ResourceKind},
        },
    };

    use crate::{scoped_file_system::ScopedFileSystemRuntime, service::ScopedStorageService};

    use super::storage_namespace_id;

    #[derive(Clone, Copy)]
    struct Namespace {
        user_sub: &'static str,
        application_id: Id,
    }

    impl StorageNamespace for Namespace {
        fn user_sub(&self) -> &str {
            self.user_sub
        }

        fn application_id(&self) -> Id {
            self.application_id
        }
    }

    fn standalone(root: &Path) -> io::Result<ScopedFileSystemRuntime<u8>> {
        let replicas = root.join("replicas");
        fs::create_dir_all(&replicas)?;
        ScopedFileSystemRuntime::new(root.join("control"), &replicas, 1_u8)
    }

    fn replica_directory(
        root: &Path,
        scope: &Namespace,
        resource: file_system::FileSystemId,
    ) -> PathBuf {
        root.join("replicas/databases")
            .join(scope.user_sub)
            .join(scope.application_id.to_string())
            .join(format!("{}.fs", resource.as_uuid()))
    }

    #[tokio::test]
    async fn filesystem_owner_index_survives_restart_and_tombstone() {
        let scope = Namespace {
            user_sub: "owner",
            application_id: Id::now_v7(),
        };
        let root = env::temp_dir().join(format!("fs-owner-{}", scope.application_id));
        let runtime = standalone(&root).expect("runtime");
        let resource = runtime.create_resource(&scope, None).await.expect("create");
        runtime
            .apply_deletion_tombstone(&scope, resource.id)
            .await
            .expect("tombstone");
        drop(runtime);
        let runtime = standalone(&root).expect("reopen");
        let owner = runtime
            .owner_scope(resource.id)
            .await
            .expect("lookup")
            .expect("owner");
        assert_eq!(owner.user_sub, scope.user_sub);
        assert_eq!(owner.application_id, scope.application_id);
        assert!(
            runtime
                .owner_scope(file_system::FileSystemId::new())
                .await
                .expect("unknown")
                .is_none()
        );
        drop(runtime);
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[tokio::test]
    async fn unavailable_device_root_does_not_get_recreated_by_an_open_handle() {
        let scope = Namespace {
            user_sub: "local-user",
            application_id: Id::now_v7(),
        };
        let root = env::temp_dir().join(format!("missing-fs-volume-{}", scope.application_id));
        let runtime = standalone(&root).expect("runtime");
        let resource = runtime
            .create_resource(&scope, None)
            .await
            .expect("catalog create");
        let replicas = root.join("replicas");
        assert_eq!(
            runtime.list_resources(&scope).await.expect("catalog"),
            slice::from_ref(&resource)
        );
        assert_eq!(
            fs::read_dir(&replicas).expect("empty Replica root").count(),
            0
        );
        let handle = runtime
            .open_resource(&scope, resource.id)
            .await
            .expect("open Replica");
        handle
            .client()
            .write("saved.txt", b"before")
            .await
            .expect("write retained content");
        let offline = root.join("offline-volume");
        fs::rename(&replicas, &offline).expect("remove configured volume");
        runtime
            .open_resource(&scope, resource.id)
            .await
            .expect_err("invalid Replica root or path");
        runtime
            .create_resource(&scope, None)
            .await
            .expect_err("unavailable root blocks creation");
        handle
            .client()
            .write("new.txt", b"must not persist")
            .await
            .expect_err("unavailable root blocks writes");
        assert!(!replicas.exists());
        fs::create_dir(&replicas).expect("directory underlying the unavailable volume");
        runtime
            .create_resource(&scope, None)
            .await
            .expect_err("a replacement directory is not the configured volume");
        assert_eq!(
            fs::read_dir(&replicas).expect("replacement root").count(),
            0
        );
        fs::remove_dir(&replicas).expect("remove replacement directory");
        fs::rename(&offline, &replicas).expect("restore configured volume");
        assert_eq!(
            handle
                .client()
                .read("saved.txt")
                .await
                .expect("unchanged original"),
            b"before"
        );
        drop(handle);
        drop(runtime);
        fs::remove_dir_all(root).expect("cleanup");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn replicas_reject_symlinks_and_do_not_recreate_missing_retained_data() {
        use std::os::unix::fs::symlink;

        let scope = Namespace {
            user_sub: "owner",
            application_id: Id::now_v7(),
        };
        let root = env::temp_dir().join(format!("filesystem-paths-{}", scope.application_id));
        let replicas = root.join("replicas");
        let runtime = standalone(&root).expect("runtime");
        let resource = runtime
            .create_resource(&scope, None)
            .await
            .expect("resource");
        let outside = root.join("outside");
        fs::create_dir(&outside).expect("outside directory");
        symlink(&outside, replicas.join("databases")).expect("directory link");
        runtime
            .open_resource(&scope, resource.id)
            .await
            .expect_err("invalid Replica root or path");
        assert_eq!(
            fs::read_dir(&outside).expect("outside untouched").count(),
            0
        );
        fs::remove_file(replicas.join("databases")).expect("remove link");
        runtime
            .open_resource(&scope, resource.id)
            .await
            .expect("initialize Replica")
            .client()
            .write("saved.txt", b"retained")
            .await
            .expect("retained data");
        drop(runtime);
        let path = replica_directory(&root, &scope, resource.id);
        let intact = root.join("intact");
        fs::rename(&path, &intact).expect("simulate missing Replica");
        let reopened = standalone(&root).expect("restart runtime");
        reopened
            .open_resource(&scope, resource.id)
            .await
            .expect_err("retained Replica is missing");
        assert!(!path.exists());
        fs::rename(&intact, &path).expect("restore the retained Replica");
        assert_eq!(
            reopened
                .open_resource(&scope, resource.id)
                .await
                .expect("reopen restored Replica")
                .client()
                .read("saved.txt")
                .await
                .expect("retained bytes"),
            b"retained"
        );
        drop(reopened);
        fs::remove_dir_all(root).expect("cleanup");
    }

    async fn retire(
        runtime: &ScopedFileSystemRuntime<u8>,
        scope: &Namespace,
        resource_id: file_system::FileSystemId,
    ) {
        let file_system = runtime.open_resource(scope, resource_id).await;
        let heads = file_system.expect("local copy").history_heads().await;
        let heads = heads.expect("history");
        let entry = runtime.catalog_entry(scope, resource_id).await;
        let entry = entry.expect("catalog").expect("entry");
        let retired = runtime
            .retire_copy(scope, resource_id, Some((&entry, &heads)), async {
                Some(())
            })
            .await;
        assert!(retired.expect("retire copy"));
    }

    async fn free(
        runtime: &ScopedFileSystemRuntime<u8>,
        scope: &Namespace,
        resource_id: file_system::FileSystemId,
    ) {
        retire(runtime, scope, resource_id).await;
        runtime.remove_retired_copies().await.expect("remove copy");
    }

    async fn assert_tombstone_blocks_cached_reopen(
        runtime: &ScopedFileSystemRuntime<u8>,
        scope: &Namespace,
        resource_id: file_system::FileSystemId,
    ) {
        assert!(
            ScopedStorageService::open_resource(
                runtime,
                Namespace {
                    user_sub: "owner",
                    application_id: scope.application_id,
                },
                resource_id,
            )
            .await
            .is_err(),
            "authoritative Tombstone denies a cached-generation scoped reopen"
        );
        runtime
            .open_resource(scope, resource_id)
            .await
            .expect_err("Tombstone blocks reopen");
        assert_eq!(
            runtime
                .list_resources(scope)
                .await
                .expect("deleted catalog lists"),
            [] as [file_system::FileSystemResource; 0]
        );
        assert!(
            runtime
                .is_tombstoned(scope, resource_id)
                .await
                .expect("logical ID retains its Tombstone")
        );
        assert!(
            runtime
                .register_selected_resource(scope, resource_id)
                .await
                .is_err(),
            "selection cannot revive the logical ID"
        );
        let retired = runtime
            .retire_copy(scope, resource_id, None, async { Some(()) })
            .await;
        assert!(retired.expect("a Tombstone permits cleanup"));
        runtime.remove_retired_copies().await.expect("remove copy");
        assert!(
            runtime
                .is_tombstoned(scope, resource_id)
                .await
                .expect("cleanup keeps the Tombstone")
        );
    }

    #[tokio::test]
    async fn shared_control_keeps_filesystem_replicas_at_the_device_root() {
        let namespace = Namespace {
            user_sub: "local-user",
            application_id: Id::now_v7(),
        };
        let directory =
            env::temp_dir().join(format!("shared-filesystem-{}", namespace.application_id));
        let root = directory.join("control");
        let replica_root = directory.join("device-replicas");
        fs::create_dir_all(&replica_root).expect("configured Replica root");
        let database = EmbeddedDatabase::open(&root).await.expect("host");
        database
            .client()
            .execute_sql("CREATE TABLE control_probe (id UUID PRIMARY KEY)", None)
            .await
            .expect("explicit control schema");
        let runtime = ScopedFileSystemRuntime::with_shared(database.storage(), &replica_root, 1_u8)
            .expect("runtime");
        let resource = runtime
            .create_resource(&namespace, Some("Documents".into()))
            .await
            .expect("resource");
        let filesystem = runtime
            .open_resource(&namespace, resource.id)
            .await
            .expect("filesystem");
        filesystem
            .client()
            .write("saved.txt", b"durable local content")
            .await
            .expect("write file");
        let replica = replica_root
            .join("databases/local-user")
            .join(namespace.application_id.to_string())
            .join(format!("{}.fs", resource.id.as_uuid()));
        assert!(replica.is_dir(), "content belongs at the Device root");
        let passthrough = runtime
            .create_resource(&namespace, Some("Remote".into()))
            .await
            .expect("passthrough resource");
        runtime
            .set_resource_residency(
                &namespace,
                passthrough.id,
                file_system::Residency::Passthrough,
            )
            .await
            .expect("passthrough policy");
        drop(filesystem);
        drop(runtime);
        drop(database);
        let database = EmbeddedDatabase::open(&root).await.expect("restart host");
        let runtime = ScopedFileSystemRuntime::with_shared(database.storage(), &replica_root, 1_u8)
            .expect("restart runtime");
        assert_eq!(
            runtime.list_resources(&namespace).await.expect("catalog"),
            vec![resource.clone(), passthrough.clone()]
        );
        let filesystem = runtime
            .open_resource(&namespace, resource.id)
            .await
            .expect("reopen resource");
        assert_eq!(
            runtime
                .open_resource(&namespace, passthrough.id)
                .await
                .expect("passthrough resource")
                .residency("")
                .expect("retained mode"),
            file_system::Residency::Passthrough
        );
        assert_eq!(
            filesystem
                .client()
                .read("saved.txt")
                .await
                .expect("retained content"),
            b"durable local content"
        );

        fs::remove_dir_all(directory).expect("cleanup");
    }

    #[tokio::test]
    async fn overlapping_residency_updates_preserve_live_and_reopened_mode_order() {
        use std::{
            future::Future,
            task::{Context, Poll, Waker},
        };

        use file_system::Residency;
        use tokio::sync::oneshot;

        for (first_mode, second_mode) in [
            (Residency::Passthrough, Residency::Full),
            (Residency::Full, Residency::Passthrough),
        ] {
            let namespace = Namespace {
                user_sub: "user",
                application_id: Id::now_v7(),
            };
            let root =
                env::temp_dir().join(format!("residency-order-{}", namespace.application_id));
            let runtime = standalone(&root).expect("runtime opens");
            let resource = runtime
                .create_resource(&namespace, None)
                .await
                .expect("resource created");
            let unrelated = runtime
                .create_resource(&namespace, None)
                .await
                .expect("unrelated copy created");
            let (release, wait) = oneshot::channel();
            let mut wait = Some(wait);
            let mut first = Box::pin(runtime.set_resource_residency_checked(
                &namespace,
                resource.id,
                first_mode,
                || {
                    let wait = wait.take().expect("single authorization check");
                    async move {
                        wait.await
                            .expect("release first current authorization check");
                        Ok::<(), String>(())
                    }
                },
            ));
            let mut context = Context::from_waker(Waker::noop());
            assert!(first.as_mut().poll(&mut context).is_pending());
            let mut second =
                Box::pin(runtime.set_resource_residency(&namespace, resource.id, second_mode));
            let second_poll = second.as_mut().poll(&mut context);
            runtime
                .set_resource_residency(&namespace, unrelated.id, first_mode)
                .await
                .expect("unrelated copy is not blocked");
            release.send(()).expect("release paused update");
            first.await.expect("first update succeeds");
            match second_poll {
                Poll::Ready(result) => result.expect("second update succeeds"),
                Poll::Pending => second
                    .as_mut()
                    .await
                    .expect("queued second update succeeds"),
            }
            drop(second);
            let live = runtime
                .open_resource(&namespace, resource.id)
                .await
                .expect("live copy");
            assert_eq!(live.residency("").expect("live mode"), second_mode);
            drop(live);
            drop(runtime);
            let reopened = standalone(&root).expect("native reopen");
            assert_eq!(
                reopened
                    .open_resource(&namespace, resource.id)
                    .await
                    .expect("reopened copy")
                    .residency("")
                    .expect("reopened mode"),
                second_mode,
            );
            drop(reopened);
            fs::remove_dir_all(root).expect("remove owned test directory");
        }
    }

    #[tokio::test]
    async fn queued_residency_update_rechecks_current_authorization_before_publication() {
        use std::{
            future::Future,
            sync::atomic::{AtomicBool, Ordering},
            task::{Context, Waker},
        };

        use file_system::Residency;
        use tokio::sync::oneshot;

        let namespace = Namespace {
            user_sub: "user",
            application_id: Id::now_v7(),
        };
        let root = env::temp_dir().join(format!("residency-recheck-{}", namespace.application_id));
        let runtime = standalone(&root).expect("runtime opens");
        let resource = runtime
            .create_resource(&namespace, None)
            .await
            .expect("resource created");
        let (release, wait) = oneshot::channel();
        let mut wait = Some(wait);
        let mut first = Box::pin(runtime.set_resource_residency_checked(
            &namespace,
            resource.id,
            Residency::Passthrough,
            || {
                let wait = wait.take().expect("single authorization check");
                async move {
                    wait.await.expect("release first check");
                    Ok::<(), String>(())
                }
            },
        ));
        let denied = AtomicBool::new(false);
        let mut queued = Box::pin(runtime.set_resource_residency_checked(
            &namespace,
            resource.id,
            Residency::Full,
            || async {
                if denied.load(Ordering::SeqCst) {
                    Err("current authorization denied".to_owned())
                } else {
                    Ok(())
                }
            },
        ));
        let mut context = Context::from_waker(Waker::noop());
        assert!(first.as_mut().poll(&mut context).is_pending());
        assert!(queued.as_mut().poll(&mut context).is_pending());
        denied.store(true, Ordering::SeqCst);
        release.send(()).expect("release first update");
        first.await.expect("first update admitted");
        assert_eq!(queued.await, Err("current authorization denied".to_owned()));
        let live = runtime
            .open_resource(&namespace, resource.id)
            .await
            .expect("live copy");
        assert_eq!(
            live.residency("").expect("live mode"),
            Residency::Passthrough
        );
        drop(live);
        drop(runtime);
        let reopened = standalone(&root).expect("native reopen");
        assert_eq!(
            reopened
                .open_resource(&namespace, resource.id)
                .await
                .expect("reopened copy")
                .residency("")
                .expect("reopened mode"),
            Residency::Passthrough,
        );
        drop(reopened);
        fs::remove_dir_all(root).expect("remove owned test directory");
    }

    #[test]
    fn rejects_path_traversal_subjects() {
        for user_sub in [".", ".."] {
            let namespace = Namespace {
                user_sub,
                application_id: Id::now_v7(),
            };
            storage_namespace_id(&namespace).unwrap_err();
        }
    }

    #[tokio::test]
    async fn registers_selected_resource_without_overriding_a_tombstone() {
        let root = env::temp_dir().join(format!("selected-filesystem-runtime-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let namespace = Namespace {
            user_sub: "user",
            application_id: Id::now_v7(),
        };
        let runtime = standalone(&root).expect("runtime opens");
        let selected_id = file_system::FileSystemId::new();
        runtime
            .register_selected_resource(&namespace, selected_id)
            .await
            .expect("selected resource is registered");
        assert!(
            runtime
                .contains(
                    &namespace,
                    &ResourceIdentity {
                        kind: ResourceKind::FileSystem,
                        id: selected_id.as_uuid().to_string(),
                    },
                )
                .await
                .expect("selected resource is in the namespace catalog")
        );
        runtime
            .open_resource(&namespace, selected_id)
            .await
            .expect("selected filesystem opens");
        runtime
            .delete_resource(&namespace, selected_id)
            .await
            .expect("selected filesystem tombstones");
        assert!(
            runtime
                .register_selected_resource(&namespace, selected_id)
                .await
                .is_err(),
            "a selected-resource projection cannot revive a local tombstone"
        );
        drop(runtime);
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn imported_deletion_tombstone_survives_runtime_restart() {
        let root = env::temp_dir().join(format!("filesystem-tombstone-runtime-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let namespace = Namespace {
            user_sub: "user",
            application_id: Id::now_v7(),
        };
        let resource_id = file_system::FileSystemId::new();
        let runtime = standalone(&root).expect("runtime opens");
        runtime
            .register_selected_resource(&namespace, resource_id)
            .await
            .expect("resource projection registers");
        runtime
            .apply_deletion_tombstone(&namespace, resource_id)
            .await
            .expect("remote deletion tombstone applies");
        drop(runtime);
        let runtime = standalone(&root).expect("runtime reopens");
        assert!(
            runtime
                .list_resources(&namespace)
                .await
                .expect("catalog lists resources")
                .iter()
                .all(|resource| resource.id != resource_id),
            "deleted filesystem stays absent after restart"
        );
        assert!(
            runtime
                .register_selected_resource(&namespace, resource_id)
                .await
                .is_err(),
            "selection cannot revive a replicated tombstone"
        );
        drop(runtime);
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines, reason = "one scenario")]
    async fn a_freed_copy_can_arrive_again_but_revokes_old_scoped_session() {
        let root = env::temp_dir().join(format!("fs-generation-{}", Id::now_v7()));
        let scope = Namespace {
            user_sub: "owner",
            application_id: Id::now_v7(),
        };
        let runtime = standalone(&root).expect("runtime");
        let resource = runtime
            .create_resource(&scope, Some("stable".into()))
            .await
            .expect("create");
        let old = runtime
            .open_resource(&scope, resource.id)
            .await
            .expect("old owner");
        old.client()
            .write("old.txt", b"old copy")
            .await
            .expect("Full write");
        let replica = replica_directory(&root, &scope, resource.id);
        assert!(replica.is_dir());
        let session = ScopedStorageService::open_resource(&runtime, scope, resource.id)
            .await
            .expect("retained scoped session");
        let confirmed = old.history_heads().await.expect("history");
        let entry = runtime.catalog_entry(&scope, resource.id).await;
        let entry = entry.expect("catalog").expect("entry");
        old.client()
            .write("late.txt", b"late")
            .await
            .expect("late write");
        let retired = runtime
            .retire_copy(&scope, resource.id, Some((&entry, &confirmed)), async {
                Some(())
            })
            .await;
        assert!(!retired.expect("check"), "a later write keeps the copy");
        assert_eq!(
            old.client().read("late.txt").await.expect("usable"),
            b"late"
        );
        free(&runtime, &scope, resource.id).await;
        assert!(!replica.exists());
        old.client().write("denied.txt", b"no").await.unwrap_err();
        runtime
            .open_resource(&scope, resource.id)
            .await
            .expect_err("a freed copy cannot reopen");
        runtime
            .register_selected_resource(&scope, resource.id)
            .await
            .expect("the Resource arrives again");
        let fresh = runtime
            .open_resource(&scope, resource.id)
            .await
            .expect("fresh generation");
        fresh
            .client()
            .write("new.txt", b"new copy")
            .await
            .expect("fresh owner writes");
        assert!(replica.is_dir());
        old.client()
            .write("new.txt", b"stale overwrite")
            .await
            .expect_err("old owner cannot write at the reused path");
        assert_eq!(
            fresh
                .client()
                .read("new.txt")
                .await
                .expect("unmodified new copy"),
            b"new copy"
        );
        assert!(
            session
                .execute(StorageRequest::Write {
                    path: "resurrect.txt".into(),
                    content: b"no".to_vec()
                })
                .await
                .is_err(),
            "old scoped session cannot follow new generation"
        );
        assert_eq!(
            runtime
                .list_resources(&scope)
                .await
                .expect("stable catalog"),
            vec![file_system::FileSystemResource {
                id: resource.id,
                name: None,
            }]
        );
        drop(fresh);
        drop(old);
        drop(session);
        drop(runtime);
        let reopened = standalone(&root).expect("restart");
        let fresh = reopened
            .open_resource(&scope, resource.id)
            .await
            .expect("durable generation");
        assert_eq!(
            fresh.client().read("new.txt").await.expect("fresh content"),
            b"new copy"
        );
        fresh.client().read("old.txt").await.unwrap_err();
        drop(fresh);
        drop(reopened);
        fs::remove_dir_all(root).expect("fixture cleanup");
    }

    #[tokio::test]
    async fn cached_generation_rejects_reopen_after_local_deletion() {
        cached_generation_rejects_reopen_after_tombstone(false).await;
    }

    #[tokio::test]
    async fn cached_generation_rejects_reopen_after_learned_tombstone() {
        cached_generation_rejects_reopen_after_tombstone(true).await;
    }

    async fn cached_generation_rejects_reopen_after_tombstone(learned: bool) {
        let root = env::temp_dir().join(format!("fs-generation-tombstone-{}", Id::now_v7()));
        let scope = Namespace {
            user_sub: "owner",
            application_id: Id::now_v7(),
        };
        let runtime = standalone(&root).expect("runtime opens");
        let resource = runtime
            .create_resource(&scope, Some("stable".into()))
            .await
            .expect("resource creates");
        runtime
            .open_resource(&scope, resource.id)
            .await
            .expect("original generation opens");
        free(&runtime, &scope, resource.id).await;
        runtime
            .register_selected_resource(&scope, resource.id)
            .await
            .expect("the Resource arrives again");
        let session = ScopedStorageService::open_resource(
            &runtime,
            Namespace {
                user_sub: "owner",
                application_id: scope.application_id,
            },
            resource.id,
        )
        .await
        .expect("fresh scoped generation opens");
        session
            .execute(StorageRequest::Write {
                path: "new.txt".into(),
                content: b"new copy".to_vec(),
            })
            .await
            .expect("fresh scoped generation writes");
        assert_eq!(
            runtime.list_resources(&scope).await.expect("live catalog"),
            vec![file_system::FileSystemResource {
                id: resource.id,
                name: None,
            }]
        );
        if learned {
            runtime
                .apply_deletion_tombstone(&scope, resource.id)
                .await
                .expect("learned Tombstone applies");
        } else {
            assert!(
                runtime
                    .delete_resource(&scope, resource.id)
                    .await
                    .expect("local deletion applies")
            );
        }
        assert_tombstone_blocks_cached_reopen(&runtime, &scope, resource.id).await;
        drop(session);
        drop(runtime);
        let restarted = standalone(&root).expect("runtime restarts");
        assert!(
            restarted
                .is_tombstoned(&scope, resource.id)
                .await
                .expect("Tombstone survives restart")
        );
        restarted
            .open_resource(&scope, resource.id)
            .await
            .expect_err("persisted Tombstone blocks reopen");
        drop(restarted);
        fs::remove_dir_all(root).expect("fixture cleanup");
    }

    #[tokio::test]
    async fn passthrough_domain_read_requires_peer_even_when_old_content_is_cached() {
        let root = env::temp_dir().join(format!("cached-passthrough-{}", Id::now_v7()));
        let scope = Namespace {
            user_sub: "owner",
            application_id: Id::now_v7(),
        };
        let runtime = standalone(&root).expect("runtime");
        let resource = runtime
            .create_resource(&scope, None)
            .await
            .expect("catalog");
        let owner = runtime
            .open_resource(&scope, resource.id)
            .await
            .expect("owner");
        owner
            .client()
            .write("cached.txt", b"must not fall back")
            .await
            .expect("Full content");
        runtime
            .set_resource_residency(&scope, resource.id, file_system::Residency::Passthrough)
            .await
            .expect("local choice");
        let session = ScopedStorageService::open_resource(&runtime, scope, resource.id)
            .await
            .expect("scoped session");
        assert!(
            session
                .execute(StorageRequest::Read {
                    path: "cached.txt".into()
                })
                .await
                .is_err(),
            "Passthrough requires a reachable authorized Full peer, not local cached bytes"
        );
        drop(session);
        drop(owner);
        drop(runtime);
        fs::remove_dir_all(root).expect("fixture cleanup");
    }

    #[tokio::test]
    async fn passthrough_resource_stays_read_only_after_offline_restart() {
        let root = env::temp_dir().join(format!("passthrough-resource-{}", Id::now_v7()));
        let scope = Namespace {
            user_sub: "owner",
            application_id: Id::now_v7(),
        };
        let runtime = standalone(&root).expect("runtime");
        let resource = runtime
            .create_resource(&scope, None)
            .await
            .expect("resource");
        let filesystem = runtime
            .open_resource(&scope, resource.id)
            .await
            .expect("Full copy");
        filesystem
            .client()
            .write("local.txt", b"local")
            .await
            .expect("Full writes");
        runtime
            .set_resource_residency(&scope, resource.id, file_system::Residency::Passthrough)
            .await
            .expect("local residency choice");
        filesystem
            .client()
            .write("denied.txt", b"no")
            .await
            .unwrap_err();
        drop(filesystem);
        drop(runtime);
        let reopened = standalone(&root).expect("offline reopen");
        let filesystem = reopened
            .open_resource(&scope, resource.id)
            .await
            .expect("Passthrough copy");
        assert_eq!(
            filesystem.residency("").expect("persisted residency"),
            file_system::Residency::Passthrough
        );
        filesystem
            .client()
            .write("denied.txt", b"no")
            .await
            .unwrap_err();
        assert!(
            filesystem.client().read("local.txt").await.is_err(),
            "no reachable Full peer; do not pretend cached content is available"
        );
        drop(filesystem);
        drop(reopened);
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[tokio::test]
    async fn an_interrupted_removal_completes_after_restart_without_a_tombstone() {
        let root = env::temp_dir().join(format!("retired-filesystem-runtime-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let namespace = Namespace {
            user_sub: "user",
            application_id: Id::now_v7(),
        };
        let runtime = standalone(&root).expect("runtime opens");
        let projected_id = file_system::FileSystemId::new();
        runtime
            .register_selected_resource(&namespace, projected_id)
            .await
            .expect("selected resource is registered");
        let projected = runtime
            .open_resource(&namespace, projected_id)
            .await
            .expect("projected filesystem opens");
        projected
            .client()
            .write("cached.txt", b"local copy")
            .await
            .expect("write projected content");
        let projected_root = root
            .join("replicas/databases")
            .join(namespace.user_sub)
            .join(namespace.application_id.to_string())
            .join(format!("{}.fs", projected_id.as_uuid()));
        assert!(projected_root.exists());
        let session = ScopedStorageService::open_resource(&runtime, namespace, projected_id)
            .await
            .expect("open domain session before retirement");

        retire(&runtime, &namespace, projected_id).await;
        assert!(
            session
                .execute(StorageRequest::Write {
                    path: "denied.txt".into(),
                    content: b"deny".to_vec()
                })
                .await
                .is_err(),
            "issued domain session must not continue after retirement"
        );
        drop(projected);
        runtime
            .register_selected_resource(&namespace, projected_id)
            .await
            .expect_err("the Resource cannot arrive while its removal is pending");
        drop(session);
        drop(runtime);
        assert!(projected_root.exists());

        let reopened = standalone(&root).expect("restart");
        reopened
            .open_resource(&namespace, projected_id)
            .await
            .expect_err("retirement survives a restart");
        for _ in 0..2 {
            reopened.remove_retired_copies().await.expect("remove copy");
            assert!(!projected_root.exists());
        }
        assert_eq!(reopened.identities().await.expect("identities").len(), 0);
        assert!(
            !reopened
                .is_tombstoned(&namespace, projected_id)
                .await
                .expect("catalog")
        );
        drop(reopened);
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn manages_multiple_resources_per_namespace_and_blocks_deleted_opens() {
        let root = env::temp_dir().join(format!("storage-resource-runtime-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let application_id = Id::now_v7();
        let namespace = Namespace {
            user_sub: "user",
            application_id,
        };
        let runtime = standalone(&root).expect("runtime opens");
        let first = runtime
            .create_resource(&namespace, Some("same".into()))
            .await
            .expect("first resource is created");
        let second = runtime
            .create_resource(&namespace, Some("same".into()))
            .await
            .expect("second resource is created");
        assert_ne!(first.id, second.id);
        let identity = ResourceIdentity {
            kind: ResourceKind::FileSystem,
            id: first.id.as_uuid().to_string(),
        };
        assert!(
            runtime
                .contains(&namespace, &identity)
                .await
                .expect("catalog lookup works")
        );

        assert!(
            !runtime
                .contains(
                    &namespace,
                    &ResourceIdentity {
                        kind: ResourceKind::Sql,
                        id: identity.id.clone(),
                    },
                )
                .await
                .expect("cross-kind lookup works")
        );
        assert_eq!(
            runtime
                .list_resources(&namespace)
                .await
                .expect("resources list"),
            vec![first.clone(), second]
        );

        let first_fs = runtime
            .open_resource(&namespace, first.id)
            .await
            .expect("first filesystem opens");
        let other_namespace = Namespace {
            user_sub: "other",
            application_id,
        };
        assert!(
            !runtime
                .contains(&other_namespace, &identity)
                .await
                .expect("foreign lookup works")
        );
        runtime
            .open_resource(&other_namespace, first.id)
            .await
            .expect_err("foreign namespace cannot open a resource");
        assert!(
            runtime
                .delete_resource(&namespace, first.id)
                .await
                .expect("resource deletes")
        );
        runtime
            .open_resource(&namespace, first.id)
            .await
            .expect_err("deleted resource cannot reopen");
        first_fs.client().list("").await.unwrap();
        drop(first_fs);
        drop(runtime);

        let reopened = standalone(&root).expect("runtime reopens");
        assert_eq!(
            reopened
                .list_resources(&namespace)
                .await
                .expect("catalog reopens")
                .len(),
            1
        );
        let _ = fs::remove_dir_all(root);
    }
}
