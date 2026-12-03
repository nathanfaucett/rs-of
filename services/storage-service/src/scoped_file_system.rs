use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Debug},
    fs, io,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex as StdMutex},
};

use file_system::{
    CatalogEntry, FileSystem, FileSystemCatalog, FileSystemId, FileSystemResource, Residency,
};
use of_model::{
    id::Id,
    storage::{
        namespace::StorageNamespace,
        resource_catalog::{ResourceCatalog, ResourceIdentity, ResourceKind},
    },
};
use ofdb_kv::{Database as KvDatabase, SharedDatabase as KvSharedDatabase, Value as KvValue};
use serde::{Serialize, de::DeserializeOwned};
use tokio::sync::{Mutex, watch};

use crate::{
    local_copy::{CopyScope, LocalCopyPolicy},
    persistence::{error, run},
};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Deserialize, Serialize)]
struct StorageNamespaceId {
    user_sub: String,
    application_id: Id,
}

impl StorageNamespace for StorageNamespaceId {
    fn user_sub(&self) -> &str {
        &self.user_sub
    }
    fn application_id(&self) -> Id {
        self.application_id
    }
}

pub(crate) type ContentReader = Arc<
    dyn Fn(
            String,
            Id,
            FileSystemId,
            String,
        ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send>>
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
    shared: Option<KvSharedDatabase>,
    local_peer: PeerId,
    pub(crate) local_copies: Arc<LocalCopyPolicy>,
    pub(crate) content_reader: Arc<StdMutex<Option<ContentReader>>>,

    catalogs: StdMutex<BTreeMap<StorageNamespaceId, Arc<FileSystemCatalog>>>,
    resources: Mutex<ScopedResources<PeerId>>,
    residency_updates: StdMutex<ResidencyUpdates>,
    copy_catalogs:
        StdMutex<BTreeMap<(StorageNamespaceId, FileSystemId, u64), Arc<FileSystemCatalog>>>,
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
    /// Returns an error if the runtime root cannot be created.
    pub fn new(root: PathBuf, local_peer: PeerId) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        Self::build(root, local_peer, None)
    }

    /// Opens a filesystem runtime in a shared Storage host.
    ///
    /// # Errors
    ///
    /// Returns an error if the shared local copy policy cannot be opened.
    pub fn with_shared(storage: KvSharedDatabase, local_peer: PeerId) -> io::Result<Self> {
        Self::build(PathBuf::new(), local_peer, Some(storage))
    }

    fn build(
        root: PathBuf,
        local_peer: PeerId,
        shared: Option<KvSharedDatabase>,
    ) -> io::Result<Self> {
        let local_copies = match &shared {
            Some(storage) => LocalCopyPolicy::with_store(
                KvDatabase::open_shared(storage, "storage-filesystem-copy-policy")
                    .map_err(error)?
                    .client(),
            ),
            None => LocalCopyPolicy::new(root.join("filesystem-local-copies.json")),
        };
        Ok(Self {
            changes: watch::channel(()).0,
            root,
            shared,
            local_peer,
            local_copies: Arc::new(local_copies),
            content_reader: Arc::new(StdMutex::new(None)),
            catalogs: StdMutex::new(BTreeMap::new()),
            resources: Mutex::new(BTreeMap::new()),
            residency_updates: StdMutex::new(BTreeMap::new()),
            copy_catalogs: StdMutex::new(BTreeMap::new()),
        })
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

    /// Installs the authorized Passthrough content reader.
    ///
    /// # Errors
    ///
    /// Returns an error if the content reader lock is poisoned.
    pub fn set_content_reader<F, U>(&self, reader: F) -> Result<(), String>
    where
        F: Fn(String, Id, FileSystemId, String) -> U + Send + Sync + 'static,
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

    /// Creates a filesystem Resource in `scope`.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace, owner policy, or catalog rejects the creation.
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
        self.local_copies
            .require_owner(scope.user_sub())
            .map_err(|error| error.to_string())?;
        let resource = self
            .catalog(&id)?
            .create(name)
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
        let catalog = match &self.shared {
            Some(storage) => {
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
            }
            None => {
                let root = namespace_root(&self.root, &id);
                if !root.join("catalog.redb").is_file() {
                    return Ok(Vec::new());
                }
                FileSystemCatalog::open(root)
            }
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
        let deleted = self.is_tombstoned(scope, resource_id).await?;
        self.catalog(&id)?
            .apply_tombstone(resource_id)
            .await
            .map_err(|error| error.to_string())?;
        self.resources.lock().await.remove(&(id, resource_id));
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
            .snapshot()
            .await
            .map_err(|error| error.to_string())?
            .iter()
            .any(|entry| entry.resource.id == resource_id && entry.deleted))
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
        storage_namespace_id(scope)?;
        self.local_copies
            .require_available(scope, resource_id.as_uuid())
            .map_err(|error| error.to_string())
    }

    /// Retires and removes a managed local filesystem copy.
    ///
    /// # Errors
    ///
    /// Returns an error if the Resource is unknown or retirement cannot be completed.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on the caller's namespace type; preserve the public API"
    )]
    pub async fn remove_local_copy<S: StorageNamespace>(
        &self,
        scope: &S,
        resource_id: FileSystemId,
    ) -> Result<(), String> {
        let namespace = storage_namespace_id(scope)?;
        if !self
            .catalog(&namespace)?
            .snapshot()
            .await
            .map_err(|error| error.to_string())?
            .iter()
            .any(|entry| entry.resource.id == resource_id)
        {
            return Err("unknown local filesystem resource".into());
        }
        self.local_copies
            .retire(scope, resource_id.as_uuid())
            .map_err(|error| error.to_string())?;
        if !self
            .local_copies
            .pending()
            .map_err(|error| error.to_string())?
            .contains(&(
                namespace.user_sub.clone(),
                namespace.application_id,
                resource_id.as_uuid(),
            ))
        {
            return Ok(());
        }
        let mut resources = self.resources.lock().await;
        if !self
            .local_copies
            .pending()
            .map_err(|error| error.to_string())?
            .contains(&(
                namespace.user_sub.clone(),
                namespace.application_id,
                resource_id.as_uuid(),
            ))
        {
            return Ok(());
        }
        self.copy_catalog(&namespace, resource_id)
            .await?
            .remove_managed_copy(resource_id)
            .await
            .map_err(|error| error.to_string())?;
        resources.remove(&(namespace, resource_id));
        drop(resources);
        self.local_copies
            .complete(scope, resource_id.as_uuid())
            .map_err(|error| error.to_string())
    }

    /// Permits new local copies for an owner.
    ///
    /// # Errors
    ///
    /// Returns an error if the local copy policy cannot be updated.
    pub fn activate_owner(&self, owner: &str) -> Result<(), String> {
        self.local_copies
            .set_owner_retired(owner, false)
            .map_err(|error| error.to_string())
    }

    /// Retires and removes all managed local filesystem copies for an owner.
    ///
    /// # Errors
    ///
    /// Returns an error if owner retirement or any copy removal fails.
    pub async fn remove_owner_copies(&self, owner: &str) -> Result<(), String> {
        storage_namespace_id(&CopyScope(owner.to_owned(), Id::now_v7()))?;
        let catalogs = {
            let _resources = self.resources.lock().await;
            self.local_copies
                .set_owner_retired(owner, true)
                .map_err(|error| error.to_string())?;
            self.catalogs_on_disk()?
        };
        let mut result = Ok(());
        for (namespace, catalog) in catalogs {
            if namespace.user_sub != owner {
                continue;
            }
            for entry in catalog
                .snapshot()
                .await
                .map_err(|error| error.to_string())?
            {
                let removal = self.remove_local_copy(&namespace, entry.resource.id).await;
                result = result.and(removal);
            }
        }
        result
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
                catalog
                    .mark_projected_selected(resource_id)
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(())
            };
        }
        catalog
            .import_snapshot(&[CatalogEntry {
                resource: FileSystemResource {
                    id: resource_id,
                    name: None,
                },
                deleted: false,
            }])
            .await
            .map_err(|error| error.to_string())?;
        catalog
            .mark_projected(resource_id)
            .await
            .map_err(|error| error.to_string())?;
        self.changes.send_replace(());
        Ok(())
    }

    /// Retires projected Resources that are no longer selected.
    ///
    /// # Errors
    ///
    /// Returns an error if selection policy or a pending local copy cannot be reconciled.
    pub async fn remove_unselected_projected_resources(
        &self,
        selected: &[(String, Id, FileSystemId)],
    ) -> Result<(), String> {
        let tracked = selected
            .iter()
            .map(|(owner, application_id, resource_id)| {
                (owner.clone(), *application_id, resource_id.as_uuid())
            })
            .collect::<Vec<_>>();
        match self.local_copies.reconcile_selected(&tracked) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::Unsupported => {}
            Err(error) => return Err(error.to_string()),
        }
        let selected = selected
            .iter()
            .map(|(owner, application_id, resource_id)| {
                (
                    StorageNamespaceId {
                        user_sub: owner.clone(),
                        application_id: *application_id,
                    },
                    *resource_id,
                )
            })
            .collect::<BTreeSet<_>>();
        let catalogs = self.catalogs_on_disk()?;

        for (namespace, catalog) in catalogs {
            for resource_id in catalog
                .projected_selected()
                .await
                .map_err(|error| error.to_string())?
            {
                if selected.contains(&(namespace.clone(), resource_id)) {
                    continue;
                }
                self.local_copies
                    .retire(&namespace, resource_id.as_uuid())
                    .map_err(|error| error.to_string())?;
            }
        }
        for (owner, app, id) in self
            .local_copies
            .pending()
            .map_err(|error| error.to_string())?
        {
            let scope = CopyScope(owner, app);
            let namespace = storage_namespace_id(&scope)?;
            let resource_id =
                FileSystemId::parse(&id.to_string()).map_err(|error| error.to_string())?;
            if self
                .catalog(&namespace)?
                .snapshot()
                .await
                .map_err(|error| error.to_string())?
                .iter()
                .any(|entry| entry.resource.id == resource_id)
            {
                self.remove_local_copy(&scope, resource_id).await?;
            } else {
                self.local_copies
                    .complete(&scope, id)
                    .map_err(|error| error.to_string())?;
            }
        }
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
    pub async fn set_resource_residency<S: StorageNamespace>(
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
        check: F,
    ) -> Result<(), E>
    where
        S: StorageNamespace,
        F: FnOnce() -> U,
        U: Future<Output = Result<(), E>>,
        E: From<String>,
    {
        let key = (storage_namespace_id(scope).map_err(E::from)?, resource_id);
        let update = Arc::clone(
            self.residency_updates
                .lock()
                .map_err(|_error| E::from("residency update locks poisoned".to_owned()))?
                .entry(key)
                .or_default(),
        );
        let _update = update.lock().await;
        let filesystem = self
            .open_resource(scope, resource_id)
            .await
            .map_err(E::from)?;
        check().await?;
        self.require_local_copy(scope, resource_id)
            .map_err(E::from)?;
        self.local_copies
            .set_passthrough(
                scope,
                resource_id.as_uuid(),
                residency == Residency::Passthrough,
            )
            .map_err(|error| E::from(error.to_string()))?;
        filesystem
            .set_residency("", residency)
            .await
            .map_err(|error| E::from(error.to_string()))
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
        self.require_local_copy(scope, resource_id)?;
        let id = storage_namespace_id(scope)?;
        let mut resources = self.resources.lock().await;
        self.require_local_copy(scope, resource_id)?;
        if let Some(file_system) = resources.get(&(id.clone(), resource_id)) {
            let file_system = Arc::clone(file_system);
            drop(resources);
            return Ok(file_system);
        }
        let file_system = Arc::new(
            self.copy_catalog(&id, resource_id)
                .await?
                .open_filesystem(resource_id, self.local_peer.clone())
                .await
                .map_err(|error| error.to_string())?,
        );
        let residency = if self
            .local_copies
            .passthrough(scope, resource_id.as_uuid())
            .map_err(|error| error.to_string())?
        {
            Residency::Passthrough
        } else {
            Residency::Full
        };
        file_system
            .set_residency("", residency)
            .await
            .map_err(|error| error.to_string())?;
        resources.insert((id, resource_id), Arc::clone(&file_system));
        drop(resources);
        self.changes.send_replace(());
        Ok(file_system)
    }

    async fn copy_catalog(
        &self,
        namespace: &StorageNamespaceId,
        resource_id: FileSystemId,
    ) -> Result<Arc<FileSystemCatalog>, String> {
        let generation = self
            .local_copies
            .generation(namespace, resource_id.as_uuid())
            .map_err(|error| error.to_string())?;
        if generation == 0 {
            return self.catalog(namespace);
        }
        let key = (namespace.clone(), resource_id, generation);
        let entry = self
            .catalog(namespace)?
            .snapshot()
            .await
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|entry| entry.resource.id == resource_id)
            .ok_or_else(|| "unknown filesystem identity".to_owned())?;
        let existing = {
            let catalogs = self
                .copy_catalogs
                .lock()
                .map_err(|_error| "copy catalog lock poisoned".to_owned())?;
            catalogs.get(&key).map(Arc::clone)
        };
        if let Some(catalog) = existing {
            catalog
                .import_snapshot(&[entry])
                .await
                .map_err(|error| error.to_string())?;
            return Ok(catalog);
        }
        let root = namespace_root(&self.root, namespace)
            .join("copies")
            .join(resource_id.as_uuid().to_string())
            .join(generation.to_string());
        let catalog = Arc::new(
            self.shared
                .as_ref()
                .map_or_else(
                    || FileSystemCatalog::open(root),
                    |storage| {
                        FileSystemCatalog::open_shared(
                            storage,
                            &format!(
                                "{}:copy:{}:{generation}",
                                Self::namespace_name(namespace),
                                resource_id.as_uuid()
                            ),
                        )
                    },
                )
                .map_err(|error| error.to_string())?,
        );
        catalog
            .import_snapshot(&[entry])
            .await
            .map_err(|error| error.to_string())?;
        {
            let mut catalogs = self
                .copy_catalogs
                .lock()
                .map_err(|_error| "copy catalog lock poisoned".to_owned())?;
            catalogs.insert(key, Arc::clone(&catalog))
        };
        Ok(catalog)
    }

    fn catalogs_on_disk(
        &self,
    ) -> Result<Vec<(StorageNamespaceId, Arc<FileSystemCatalog>)>, String> {
        if let Some(storage) = &self.shared {
            let registry = KvDatabase::open_shared(storage, "storage-filesystem-namespaces")
                .map_err(|error| error.to_string())?
                .client();
            let namespaces: Vec<StorageNamespaceId> = run(async {
                registry
                    .scan_prefix("namespace:")
                    .await
                    .map_err(error)?
                    .into_iter()
                    .map(|(_, value)| match value {
                        KvValue::Blob(value) => {
                            serde_json::from_slice(&value).map_err(io::Error::other)
                        }
                        KvValue::Json(value) => serde_json::from_value(
                            serde_json::Value::try_from(value).map_err(error)?,
                        )
                        .map_err(io::Error::other),
                        _ => Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "invalid filesystem namespace record",
                        )),
                    })
                    .collect()
            })
            .map_err(|error| error.to_string())?;
            return namespaces
                .into_iter()
                .map(|namespace| self.catalog(&namespace).map(|catalog| (namespace, catalog)))
                .collect();
        }
        let root = self.root.join("filesystems");
        let subjects = match fs::read_dir(root) {
            Ok(subjects) => subjects,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.to_string()),
        };
        let mut catalogs = Vec::new();
        for subject in subjects {
            let subject = subject.map_err(|error| error.to_string())?;
            if !subject
                .file_type()
                .map_err(|error| error.to_string())?
                .is_dir()
            {
                continue;
            }
            let Some(user_sub) = subject.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            for application in fs::read_dir(subject.path()).map_err(|error| error.to_string())? {
                let application = application.map_err(|error| error.to_string())?;
                if !application
                    .file_type()
                    .map_err(|error| error.to_string())?
                    .is_dir()
                {
                    continue;
                }
                let Ok(application_id) = application.file_name().to_string_lossy().parse() else {
                    continue;
                };
                let namespace = StorageNamespaceId {
                    user_sub: user_sub.clone(),
                    application_id,
                };
                if application.path().join("catalog.redb").is_file() {
                    catalogs.push((namespace.clone(), self.catalog(&namespace)?));
                }
            }
        }
        Ok(catalogs)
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
                        let value = serde_json::to_vec(id).map_err(io::Error::other)?;
                        registry
                            .set(&format!("namespace:{name}"), KvValue::Blob(value), None)
                            .await
                            .map_err(error)
                    })
                    .map_err(|error| error.to_string())?;
                    FileSystemCatalog::open_shared(storage, &name)
                }
                None => FileSystemCatalog::open(namespace_root(&self.root, id)),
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
    use std::{env, fs, path::Path, process};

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

    async fn assert_retirement_and_reselection(
        root: &Path,
        namespace: &Namespace,
        resource: file_system::FileSystemResource,
        passthrough: file_system::FileSystemResource,
    ) {
        let database = EmbeddedDatabase::open(root)
            .await
            .expect("restart retired host");
        let runtime = ScopedFileSystemRuntime::with_shared(database.storage(), 1_u8)
            .expect("retired runtime");
        runtime
            .open_resource(namespace, resource.id)
            .await
            .expect_err("retired owner cannot reopen a resource");
        runtime.create_resource(namespace, None).await.unwrap_err();
        assert_eq!(
            runtime
                .list_resources(namespace)
                .await
                .expect("retained identity"),
            vec![resource.clone(), passthrough]
        );
        runtime
            .activate_owner(namespace.user_sub)
            .expect("restore owner");
        runtime
            .remove_unselected_projected_resources(&[(
                namespace.user_sub.to_owned(),
                namespace.application_id,
                resource.id,
            )])
            .await
            .expect("reselect fresh copy");
        let fresh = runtime
            .open_resource(namespace, resource.id)
            .await
            .expect("fresh generation");
        fresh.read("saved.txt").await.unwrap_err();
        fresh
            .write("new.txt", b"new generation")
            .await
            .expect("write fresh copy");
        drop(fresh);
        drop(runtime);
        drop(database);
        let database = EmbeddedDatabase::open(root)
            .await
            .expect("restart reselected host");
        let runtime = ScopedFileSystemRuntime::with_shared(database.storage(), 1_u8)
            .expect("reselected runtime");
        let fresh = runtime
            .open_resource(namespace, resource.id)
            .await
            .expect("retained generation");
        assert_eq!(
            fresh.read("new.txt").await.expect("retained fresh content"),
            b"new generation"
        );
        assert_eq!(
            fs::read_dir(root)
                .expect("single host after reselection")
                .count(),
            1
        );
        drop(fresh);
        drop(runtime);
        drop(database);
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
        runtime
            .remove_local_copy(scope, resource_id)
            .await
            .expect("tombstoned generation still permits managed-copy cleanup");
    }

    async fn retire_locally_created_copy(
        runtime: &ScopedFileSystemRuntime<u8>,
        root: &Path,
        namespace: &Namespace,
    ) -> file_system::FileSystemId {
        let local = runtime
            .create_resource(namespace, Some("local".into()))
            .await
            .expect("create local resource");
        let local_fs = runtime
            .open_resource(namespace, local.id)
            .await
            .expect("local resource opens");
        local_fs
            .write("local.txt", b"keep")
            .await
            .expect("write owner content");
        let local_root = root
            .join("filesystems")
            .join(namespace.user_sub)
            .join(namespace.application_id.to_string())
            .join("filesystems")
            .join(local.id.as_uuid().to_string());
        runtime
            .remove_unselected_projected_resources(&[])
            .await
            .expect("unrelated never-selected copy survives");
        assert!(local_root.exists());
        runtime
            .remove_local_copy(namespace, local.id)
            .await
            .expect("locally created copy is retired through owner");
        runtime
            .open_resource(namespace, local.id)
            .await
            .expect_err("retired local copy cannot reopen");
        drop(local_fs);
        local.id
    }

    #[tokio::test]
    async fn shared_filesystems_keep_content_residency_and_retirement_in_the_host_database() {
        let namespace = Namespace {
            user_sub: "local-user",
            application_id: Id::now_v7(),
        };
        let root = env::temp_dir().join(format!("shared-filesystem-{}", namespace.application_id));
        let database = EmbeddedDatabase::open(&root).await.expect("host");
        let runtime =
            ScopedFileSystemRuntime::with_shared(database.storage(), 1_u8).expect("runtime");
        let resource = runtime
            .create_resource(&namespace, Some("Documents".into()))
            .await
            .expect("resource");
        let filesystem = runtime
            .open_resource(&namespace, resource.id)
            .await
            .expect("filesystem");
        filesystem
            .write("saved.txt", b"durable local content")
            .await
            .expect("write file");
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
        let runtime = ScopedFileSystemRuntime::with_shared(database.storage(), 1_u8)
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
                .read("saved.txt")
                .await
                .expect("retained content"),
            b"durable local content"
        );
        runtime
            .remove_owner_copies(namespace.user_sub)
            .await
            .expect("retire discovered owner resources");
        filesystem.read("saved.txt").await.unwrap_err();
        assert_eq!(
            fs::read_dir(&root)
                .expect("one file after resource use and retirement")
                .count(),
            1
        );
        database
            .client()
            .execute_sql("SELECT * FROM users", None)
            .await
            .expect("control plane remains usable");
        drop(filesystem);
        drop(runtime);
        drop(database);
        assert_retirement_and_reselection(&root, &namespace, resource, passthrough).await;
        fs::remove_dir_all(root).expect("cleanup");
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
            let runtime = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime opens");
            let resource = runtime
                .create_resource(&namespace, None)
                .await
                .expect("resource created");
            let unrelated = runtime
                .create_resource(&namespace, None)
                .await
                .expect("unrelated copy created");
            let (release, wait) = oneshot::channel();
            let mut first = Box::pin(runtime.set_resource_residency_checked(
                &namespace,
                resource.id,
                first_mode,
                || async {
                    wait.await
                        .expect("release first current authorization check");
                    Ok::<(), String>(())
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
            let reopened = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("native reopen");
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
        let runtime = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime opens");
        let resource = runtime
            .create_resource(&namespace, None)
            .await
            .expect("resource created");
        let (release, wait) = oneshot::channel();
        let mut first = Box::pin(runtime.set_resource_residency_checked(
            &namespace,
            resource.id,
            Residency::Passthrough,
            || async {
                wait.await.expect("release first check");
                Ok::<(), String>(())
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
        let reopened = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("native reopen");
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
        let runtime = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime opens");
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
        let runtime = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime opens");
        runtime
            .register_selected_resource(&namespace, resource_id)
            .await
            .expect("resource projection registers");
        runtime
            .apply_deletion_tombstone(&namespace, resource_id)
            .await
            .expect("remote deletion tombstone applies");
        drop(runtime);
        let runtime = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime reopens");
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
    async fn retirement_reselection_preserves_id_but_revokes_old_scoped_session() {
        let root = env::temp_dir().join(format!("fs-generation-{}", Id::now_v7()));
        let scope = Namespace {
            user_sub: "owner",
            application_id: Id::now_v7(),
        };
        let runtime = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime");
        let resource = runtime
            .create_resource(&scope, Some("stable".into()))
            .await
            .expect("create");
        let old = runtime
            .open_resource(&scope, resource.id)
            .await
            .expect("old owner");
        old.write("old.txt", b"old copy").await.expect("Full write");
        let session = ScopedStorageService::open_resource(
            &runtime,
            Namespace {
                user_sub: "owner",
                application_id: scope.application_id,
            },
            resource.id,
        )
        .await
        .expect("retained scoped session");
        runtime
            .remove_unselected_projected_resources(&[(
                "owner".into(),
                scope.application_id,
                resource.id,
            )])
            .await
            .expect("observe selection");
        runtime
            .remove_unselected_projected_resources(&[])
            .await
            .expect("public owner cleanup succeeds with live handles");
        old.write("denied.txt", b"no").await.unwrap_err();
        runtime
            .open_resource(&scope, resource.id)
            .await
            .expect_err("retired copy cannot reopen");
        runtime
            .remove_unselected_projected_resources(&[(
                "owner".into(),
                scope.application_id,
                resource.id,
            )])
            .await
            .expect("later trusted reselection");
        let fresh = runtime
            .open_resource(&scope, resource.id)
            .await
            .expect("fresh generation");
        fresh
            .write("new.txt", b"new copy")
            .await
            .expect("fresh owner writes");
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
            vec![resource.clone()]
        );
        drop(fresh);
        drop(old);
        drop(session);
        drop(runtime);
        let reopened = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("restart");
        let fresh = reopened
            .open_resource(&scope, resource.id)
            .await
            .expect("durable generation");
        assert_eq!(
            fresh.read("new.txt").await.expect("fresh content"),
            b"new copy"
        );
        fresh.read("old.txt").await.unwrap_err();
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
        let runtime = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime opens");
        let resource = runtime
            .create_resource(&scope, Some("stable".into()))
            .await
            .expect("resource creates");
        runtime
            .open_resource(&scope, resource.id)
            .await
            .expect("original generation opens");
        let selected = [("owner".into(), scope.application_id, resource.id)];
        runtime
            .remove_unselected_projected_resources(&selected)
            .await
            .expect("selection observed");
        runtime
            .remove_unselected_projected_resources(&[])
            .await
            .expect("original generation retires");
        runtime
            .remove_unselected_projected_resources(&selected)
            .await
            .expect("later trusted reselection");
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
            vec![resource.clone()]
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
        let restarted = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime restarts");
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
        let runtime = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime");
        let resource = runtime
            .create_resource(&scope, None)
            .await
            .expect("catalog");
        let owner = runtime
            .open_resource(&scope, resource.id)
            .await
            .expect("owner");
        owner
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
        let runtime = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime");
        let resource = runtime
            .create_resource(&scope, None)
            .await
            .expect("resource");
        let filesystem = runtime
            .open_resource(&scope, resource.id)
            .await
            .expect("Full copy");
        filesystem
            .write("local.txt", b"local")
            .await
            .expect("Full writes");
        runtime
            .set_resource_residency(&scope, resource.id, file_system::Residency::Passthrough)
            .await
            .expect("local residency choice");
        filesystem.write("denied.txt", b"no").await.unwrap_err();
        drop(filesystem);
        drop(runtime);
        let reopened = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("offline reopen");
        let filesystem = reopened
            .open_resource(&scope, resource.id)
            .await
            .expect("Passthrough copy");
        assert_eq!(
            filesystem.residency("").expect("persisted residency"),
            file_system::Residency::Passthrough
        );
        filesystem.write("denied.txt", b"no").await.unwrap_err();
        assert!(
            filesystem.read("local.txt").await.is_err(),
            "no reachable Full peer; do not pretend cached content is available"
        );
        drop(filesystem);
        drop(reopened);
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[tokio::test]
    async fn deselection_retires_projected_and_created_copies_without_tombstones() {
        let root = env::temp_dir().join(format!("deselected-filesystem-runtime-{}", process::id()));
        let _ = fs::remove_dir_all(&root);
        let namespace = Namespace {
            user_sub: "user",
            application_id: Id::now_v7(),
        };
        let runtime = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime opens");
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
            .write("cached.txt", b"local copy")
            .await
            .expect("write projected content");
        let projected_root = root
            .join("filesystems")
            .join(namespace.user_sub)
            .join(namespace.application_id.to_string())
            .join("filesystems")
            .join(projected_id.as_uuid().to_string());
        assert!(projected_root.exists());
        let session = ScopedStorageService::open_resource(&runtime, namespace, projected_id)
            .await
            .expect("open domain session before deselection");

        runtime
            .remove_unselected_projected_resources(&[])
            .await
            .expect("public owner drains and retires active handles");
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
        assert!(!projected_root.exists(), "public owner removed content");
        drop(projected);

        runtime
            .remove_unselected_projected_resources(&[])
            .await
            .expect("completed cleanup is idempotent");
        assert!(!projected_root.exists());
        assert_eq!(
            runtime
                .list_resources(&namespace)
                .await
                .expect("projection identity remains in catalog")
                .len(),
            1
        );
        runtime
            .open_resource(&namespace, projected_id)
            .await
            .expect_err("deselected copy cannot reopen");
        runtime
            .register_selected_resource(&namespace, projected_id)
            .await
            .expect_err("reselection cannot bypass pending cleanup");

        let local_id = retire_locally_created_copy(&runtime, &root, &namespace).await;
        drop(session);
        drop(runtime);
        let reopened = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("offline restart");
        reopened
            .open_resource(&namespace, projected_id)
            .await
            .expect_err("deselection survives restart");
        reopened
            .open_resource(&namespace, local_id)
            .await
            .expect_err("local retirement survives restart");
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
        let runtime = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime opens");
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
                        kind: ResourceKind::Database,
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
        first_fs.list("").await.unwrap();
        drop(first_fs);
        drop(runtime);

        let reopened = ScopedFileSystemRuntime::new(root.clone(), 1_u8).expect("runtime reopens");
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
