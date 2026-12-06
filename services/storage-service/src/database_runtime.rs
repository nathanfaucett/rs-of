use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt,
    fs::{self, File},
    io,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

use of_model::{
    id::Id,
    storage::{
        database_resource::{DatabaseId, DatabaseResource},
        namespace::StorageNamespace,
    },
};
use ofdb_kv::{Client as KvClient, Database as KvDatabase, Value as KvValue};
use ofdb_sql::{Client as SqlClient, Database, SharedHost as SqlSharedHost};
use tokio::sync::{Mutex as AsyncMutex, watch};

use crate::{
    database_catalog::DatabaseCatalog,
    local_copy::{CopyScope, LocalCopyPolicy},
    persistence::{error, run},
    replica_root::ReplicaRoot,
};

type DatabaseKey = (String, Id, DatabaseId);
type KvStores = BTreeMap<DatabaseKey, Arc<KvDatabase>>;

pub struct DatabaseRuntime {
    root: ReplicaRoot,
    kv_copies: KvClient,
    catalog: DatabaseCatalog,
    kv_catalog: DatabaseCatalog,
    kv_local_copies: LocalCopyPolicy,
    local_copies: LocalCopyPolicy,
    open: Mutex<BTreeMap<DatabaseKey, Arc<Database>>>,
    kv_open: Mutex<KvStores>,
    cleanup: AsyncMutex<()>,
    kv_cleanup: AsyncMutex<()>,
    changes: watch::Sender<()>,
}

impl fmt::Debug for DatabaseRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatabaseRuntime").finish_non_exhaustive()
    }
}

impl DatabaseRuntime {
    /// Opens a standalone catalog and the Device-configured Replica root.
    ///
    /// # Errors
    ///
    /// Returns an error if the catalog or Replica root is invalid or unavailable.
    pub fn new(control_root: PathBuf, replica_root: PathBuf) -> io::Result<Self> {
        let replica_root = ReplicaRoot::open(&replica_root)?;
        let catalog = DatabaseCatalog::new(control_root.clone())?;
        let local_copies = LocalCopyPolicy::new(control_root.join("database-local-copies.json"));
        let kv_copies = KvDatabase::open(control_root.join("database-kv-copies.redb"))
            .map_err(error)?
            .client();
        Ok(Self {
            root: replica_root,
            kv_catalog: catalog.kv(),
            catalog,
            kv_local_copies: LocalCopyPolicy::with_store(kv_copies.clone()),
            kv_copies,
            local_copies,
            open: Mutex::new(BTreeMap::new()),
            kv_open: Mutex::new(BTreeMap::new()),
            cleanup: AsyncMutex::new(()),
            kv_cleanup: AsyncMutex::new(()),
            changes: watch::channel(()).0,
        })
    }

    /// Uses shared Node control state and the Device-configured Replica root.
    ///
    /// # Errors
    ///
    /// Returns an error if the Replica root or shared local copy policy is unavailable.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "preserve the shared-control constructor API"
    )]
    pub fn with_shared_control(
        storage: SqlSharedHost,
        client: SqlClient,
        replica_root: PathBuf,
    ) -> io::Result<Self> {
        let replica_root = ReplicaRoot::open(&replica_root)?;
        let policy =
            KvDatabase::open_shared(&storage, "storage-database-copy-policy").map_err(error)?;
        let kv_policy =
            KvDatabase::open_shared(&storage, "storage-kv-copy-policy").map_err(error)?;
        let catalog = DatabaseCatalog::with_client(client)?;
        Ok(Self {
            root: replica_root,
            kv_copies: kv_policy.client(),
            kv_catalog: catalog.kv(),
            catalog,
            kv_local_copies: LocalCopyPolicy::with_store(kv_policy.client()),
            local_copies: LocalCopyPolicy::with_store(policy.client()),
            open: Mutex::new(BTreeMap::new()),
            kv_open: Mutex::new(BTreeMap::new()),
            cleanup: AsyncMutex::new(()),
            kv_cleanup: AsyncMutex::new(()),
            changes: watch::channel(()).0,
        })
    }

    // An unacknowledged publication can resume, but a retained copy must never be recreated.
    fn kv_retained(&self, key: &str) -> io::Result<Option<bool>> {
        match run(async { self.kv_copies.get(key).await.map_err(error) })? {
            None => Ok(None),
            Some(KvValue::Bool(retained)) => Ok(Some(retained)),
            Some(_) => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid local KV copy state",
            )),
        }
    }

    pub fn catalog_changes(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }

    /// Creates and opens a database Resource.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace, catalog, or database cannot be initialized.
    ///
    /// # Panics
    ///
    /// Panics if an internal database copy path has no parent.
    pub fn create<S: StorageNamespace>(
        &self,
        scope: &S,
        name: Option<String>,
    ) -> io::Result<(DatabaseResource, Arc<Database>)> {
        let mut open = self
            .open
            .lock()
            .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
        self.local_copies.require_owner(scope.user_sub())?;
        self.root.require_available()?;
        let resource = self.catalog.create(scope, name)?;
        let database = self.copy_path(scope, resource.id).and_then(|path| {
            create_replica_parent(self.root.path(), &path)?;
            self.open_sql_replica(&path, true)
        });
        match database {
            Ok(database) => {
                let database = Arc::new(database);
                open.insert(database_key(scope, resource.id), Arc::clone(&database));
                drop(open);
                self.changes.send_replace(());
                Ok((resource, database))
            }
            Err(error) => {
                drop(open);
                self.catalog.delete(scope, resource.id)?;
                Err(io::Error::other(error.to_string()))
            }
        }
    }

    /// Ensures that a keyed database Resource exists and is initialized.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace, catalog, local copy, or database is invalid or unavailable.
    pub fn ensure<S: StorageNamespace>(
        &self,
        scope: &S,
        key: &str,
        name: Option<String>,
    ) -> io::Result<DatabaseResource> {
        let mut open = self
            .open
            .lock()
            .map_err(|_error| io::Error::other("runtime lock poisoned"))?;
        self.local_copies.require_owner(scope.user_sub())?;
        self.root.require_available()?;
        let (resource, initializing) = self.catalog.reserve(scope, key, name)?;
        self.require_local_copy(scope, resource.id)?;
        let path = self.copy_path(scope, resource.id)?;
        if !initializing && !path.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "database content unavailable",
            ));
        }
        if initializing {
            initialize_database(self.root.path(), &path)?;
        }
        let key = database_key(scope, resource.id);
        if let Entry::Vacant(entry) = open.entry(key) {
            let database = self.open_sql_replica(&path, false)?;
            self.local_copies
                .set_sql_initializing(scope, resource.id, false)?;
            entry.insert(Arc::new(database));
        }
        drop(open);
        if initializing {
            self.catalog.finish_creation(scope, resource.id)?;
            self.changes.send_replace(());
        }
        Ok(resource)
    }

    /// Opens an existing live database Resource.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace or local copy is invalid or the database is unavailable.
    pub fn open_existing<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<Arc<Database>>> {
        if self.catalog.get(scope, id)?.is_none() {
            return Ok(None);
        }
        self.require_local_copy(scope, id)?;
        if !self.copy_path(scope, id)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "database content unavailable",
            ));
        }
        self.open(scope, id)
    }

    /// Opens a live, provisioned SQL copy without registering or initializing it.
    /// Opening a cold copy can update the Redb header, but does not change SQL history.
    /// # Errors
    /// Returns an error for an invalid namespace, fenced copy, or storage failure.
    pub fn open_existing_for_pull<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<Arc<Database>>> {
        self.open_provisioned(scope, id)
    }

    /// Opens an existing SQL copy for receipt lookup, including after restart.
    /// # Errors
    /// Returns an error for a fenced copy or storage failure.
    pub fn open_existing_for_receipt<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<Arc<Database>>> {
        self.open_provisioned(scope, id)
    }

    fn open_provisioned<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<Arc<Database>>> {
        let mut open = self
            .open
            .lock()
            .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
        self.require_local_copy(scope, id)?;
        if self.catalog.get(scope, id)?.is_none()
            || self.local_copies.sql_initializing(scope, id)?
        {
            return Ok(None);
        }
        let key = database_key(scope, id);
        let path = self.copy_path(scope, id)?;
        if !path.try_exists()? {
            return Ok(None);
        }
        if let Some(database) = open.get(&key) {
            return Ok(Some(Arc::clone(database)));
        }
        let database = Arc::new(self.open_sql_replica(&path, false)?);
        open.insert(key, Arc::clone(&database));
        Ok(Some(database))
    }

    /// Lists live database Resources in `scope`.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog cannot be read.
    pub fn list<S: StorageNamespace>(&self, scope: &S) -> io::Result<Vec<DatabaseResource>> {
        self.catalog.list(scope)
    }

    /// Gets a live database Resource from `scope`.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog cannot be read.
    pub fn get<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<DatabaseResource>> {
        self.catalog.get(scope, id)
    }

    /// Looks up an existing keyed Resource without opening or provisioning its copy.
    /// # Errors
    /// Returns an error for an initializing Resource, invalid key, namespace, or read failure.
    pub fn get_by_creation_key<S: StorageNamespace>(
        &self,
        scope: &S,
        key: &str,
    ) -> io::Result<Option<DatabaseResource>> {
        self.catalog.get_by_creation_key(scope, key)
    }

    /// Records logical deletion. Fences sync on any open copy.
    ///
    /// # Errors
    ///
    /// Returns an error if the catalog or runtime locks cannot be updated.
    pub fn delete<S: StorageNamespace>(&self, scope: &S, id: DatabaseId) -> io::Result<bool> {
        let open = self
            .open
            .lock()
            .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
        let deleted = self.catalog.delete(scope, id)?;
        if deleted {
            if let Some(database) = open.get(&database_key(scope, id)) {
                database.fence_history_sync();
            }
            self.changes.send_replace(());
        }
        Ok(deleted)
    }

    /// Applies a deletion Tombstone. Fences sync on any open copy.
    ///
    /// # Errors
    ///
    /// Returns an error if the catalog or runtime locks cannot be updated.
    pub fn apply_tombstone<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<()> {
        let open = self
            .open
            .lock()
            .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
        let deleted = self.catalog.is_tombstoned(scope, id)?;
        self.catalog.apply_tombstone(scope, id)?;
        if let Some(database) = open.get(&database_key(scope, id)) {
            database.fence_history_sync();
        }
        if !deleted {
            self.changes.send_replace(());
        }
        Ok(())
    }

    /// Returns whether a database Resource has a deletion Tombstone.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog cannot be read.
    pub fn is_tombstoned<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<bool> {
        self.catalog.is_tombstoned(scope, id)
    }

    /// Requires the current trusted local Device selection, not handshake claims.
    ///
    /// # Errors
    ///
    /// Returns an error if selection policy or a pending local copy cannot be reconciled.
    pub async fn reconcile_selected_copies(
        &self,
        selected: &[(String, Id, DatabaseId)],
    ) -> io::Result<()> {
        match self.local_copies.reconcile_selected(selected) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::Unsupported => {}
            Err(error) => return Err(error),
        }
        for (owner, app, id) in self.local_copies.pending()? {
            let scope = CopyScope(owner, app);
            if self.catalog.lifecycle(&scope, id)?.is_none() {
                self.local_copies.complete(&scope, id)?;
            } else {
                self.remove_local_copy(&scope, id).await?;
            }
        }
        Ok(())
    }

    /// Checks that a local database copy is available.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or local copy cleanup is incomplete.
    pub fn require_local_copy<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<()> {
        self.copy_path(scope, id)?;
        self.local_copies.require_available(scope, id)
    }

    /// Retires and removes a managed local database copy.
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
        id: DatabaseId,
    ) -> io::Result<()> {
        let _cleanup = self.cleanup.lock().await;
        self.copy_path(scope, id)?;
        let Some(initializing) = self.catalog.lifecycle(scope, id)? else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "unknown local database resource",
            ));
        };
        let key = database_key(scope, id);
        let database = {
            let open = self
                .open
                .lock()
                .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
            self.local_copies.retire(scope, id)?;
            open.get(&key).cloned()
        };
        if !self
            .local_copies
            .pending()?
            .contains(&database_key(scope, id))
        {
            return Ok(());
        }
        let path = self.copy_path(scope, id)?;
        if initializing {
            remove_initializing_file(&path.with_extension("initializing.redb"))?;
        }
        if let Some(database) = database {
            database.retire_and_remove().await?;
        } else if retirement_marker(&path).exists() {
            Database::remove_retired(&path)?;
        } else if initializing {
            // No ready or selected handle can be issued for an initializing resource.
            remove_initializing_file(&path)?;
        } else if path.exists() {
            self.open_sql_replica(&path, false)?
                .retire_and_remove()
                .await?;
        }
        self.open
            .lock()
            .map_err(|_error| io::Error::other("database runtime lock poisoned"))?
            .remove(&key);
        remove_initializing_file(&retirement_marker(&path))?;
        self.local_copies.set_sql_initializing(scope, id, true)?;
        self.local_copies.complete(scope, id)
    }

    /// Permits new local copies for an owner.
    ///
    /// # Errors
    ///
    /// Returns an error if the local copy policy cannot be updated.
    pub fn activate_owner(&self, owner: &str) -> io::Result<()> {
        self.local_copies.set_owner_retired(owner, false)?;
        self.kv_local_copies.set_owner_retired(owner, false)
    }

    /// Retires and removes all managed local database copies for an owner.
    ///
    /// # Errors
    ///
    /// Returns an error if owner retirement or any copy removal fails.
    pub async fn remove_owner_copies(&self, owner: &str) -> io::Result<()> {
        let (resources, kv_resources) = {
            let _open = self
                .open
                .lock()
                .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
            let _kv = self
                .kv_open
                .lock()
                .map_err(|_error| io::Error::other("database KV runtime lock poisoned"))?;
            self.local_copies.set_owner_retired(owner, true)?;
            self.kv_local_copies.set_owner_retired(owner, true)?;
            (
                self.catalog.owner_resources(owner)?,
                self.kv_catalog.owner_resources(owner)?,
            )
        };
        let mut result = Ok(());
        for (app, id) in resources {
            let removal = self
                .remove_local_copy(&CopyScope(owner.to_owned(), app), id)
                .await;
            result = result.and(removal);
        }
        for (app, id) in kv_resources {
            let removal = self
                .remove_kv_local_copy(&CopyScope(owner.to_owned(), app), id)
                .await;
            result = result.and(removal);
        }
        result
    }

    fn register_selected(&self, scope: &impl StorageNamespace, id: DatabaseId) -> io::Result<bool> {
        if self.catalog.lifecycle(scope, id)?.is_none() {
            self.local_copies.set_sql_initializing(scope, id, true)?;
        }
        self.catalog.register_selected(scope, id)
    }

    fn open_sql_replica(&self, path: &Path, create: bool) -> io::Result<Database> {
        let root = self.root.clone();
        Database::open_replica(path, create, move || root.require_available()).map_err(error)
    }

    fn copy_path(&self, scope: &impl StorageNamespace, id: DatabaseId) -> io::Result<PathBuf> {
        self.root.require_available()?;
        database_path(self.root.path(), scope, id)
    }

    fn kv_copy_path(&self, scope: &impl StorageNamespace, id: DatabaseId) -> io::Result<PathBuf> {
        self.root.require_available()?;
        resource_path(self.root.path(), scope, id, "kv.redb")
    }

    /// Opens a selected SQL database copy.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace, selection, local copy, or database is invalid or unavailable.
    pub fn open_selected<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<Arc<Database>>> {
        self.require_local_copy(scope, id)?;
        let mut open = self
            .open
            .lock()
            .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
        self.require_local_copy(scope, id)?;
        if !self.register_selected(scope, id)? {
            return Ok(None);
        }
        let key = database_key(scope, id);
        if let Some(database) = open.get(&key) {
            let database = Arc::clone(database);
            drop(open);
            return Ok(Some(database));
        }
        let path = self.copy_path(scope, id)?;
        if self.local_copies.sql_initializing(scope, id)? {
            initialize_database(self.root.path(), &path)?;
        }
        let database = Arc::new(self.open_sql_replica(&path, false)?);
        self.local_copies.set_sql_initializing(scope, id, false)?;
        open.insert(key, Arc::clone(&database));
        drop(open);
        self.changes.send_replace(());
        Ok(Some(database))
    }

    /// Creates and provisions an independent KV Resource.
    ///
    /// # Errors
    /// Returns an error if the local copy or catalog cannot be updated.
    pub fn create_kv<S: StorageNamespace>(
        &self,
        scope: &S,
        name: Option<String>,
    ) -> io::Result<(DatabaseResource, Arc<KvDatabase>)> {
        let mut open = self.lock_kv()?;
        self.kv_local_copies.require_owner(scope.user_sub())?;
        self.root.require_available()?;
        let resource = self.kv_catalog.create(scope, name)?;
        match self.open_kv_copy(scope, resource.id, &mut open, true) {
            Ok(store) => {
                self.changes.send_replace(());
                Ok((resource, store))
            }
            Err(error) => {
                self.kv_catalog.delete(scope, resource.id)?;
                Err(error)
            }
        }
    }

    /// # Errors
    /// Returns an error if the namespace or KV catalog cannot be read.
    pub fn list_kv<S: StorageNamespace>(&self, scope: &S) -> io::Result<Vec<DatabaseResource>> {
        self.kv_catalog.list(scope)
    }

    /// # Errors
    /// Returns an error if the namespace or KV catalog cannot be read.
    pub fn get_kv<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<DatabaseResource>> {
        self.kv_catalog.get(scope, id)
    }

    /// # Errors
    /// Returns an error if the KV catalog or runtime lock cannot be updated.
    pub fn delete_kv<S: StorageNamespace>(&self, scope: &S, id: DatabaseId) -> io::Result<bool> {
        let _open = self.lock_kv()?;
        let deleted = self.kv_catalog.delete(scope, id)?;
        if deleted {
            self.changes.send_replace(());
        }
        Ok(deleted)
    }

    /// # Errors
    /// Returns an error if the KV catalog or runtime lock cannot be updated.
    pub fn apply_kv_tombstone<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<()> {
        let _open = self.lock_kv()?;
        let already_deleted = self.kv_catalog.is_tombstoned(scope, id)?;
        self.kv_catalog.apply_tombstone(scope, id)?;
        if !already_deleted {
            self.changes.send_replace(());
        }
        Ok(())
    }

    /// # Errors
    /// Returns an error if the namespace or KV catalog cannot be read.
    pub fn is_kv_tombstoned<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<bool> {
        self.kv_catalog.is_tombstoned(scope, id)
    }

    fn lock_kv(&self) -> io::Result<MutexGuard<'_, KvStores>> {
        self.kv_open
            .lock()
            .map_err(|_error| io::Error::other("database KV runtime lock poisoned"))
    }

    /// # Errors
    /// Returns an error if the namespace is invalid or local KV cleanup is incomplete.
    pub fn require_kv_local_copy<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<()> {
        self.kv_copy_path(scope, id)?;
        self.kv_local_copies.require_available(scope, id)
    }

    /// Opens a live, provisioned KV copy without registering or creating it.
    ///
    /// # Errors
    /// Returns an error if the local copy is fenced or unavailable.
    pub fn open_kv_existing<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<Arc<KvDatabase>>> {
        let mut open = self.lock_kv()?;
        self.require_kv_local_copy(scope, id)?;
        if self.kv_catalog.get(scope, id)?.is_none() {
            return Ok(None);
        }
        self.open_kv_copy(scope, id, &mut open, false).map(Some)
    }

    /// Provisions a selected KV copy without changing the SQL catalog.
    ///
    /// # Errors
    /// Returns an error if the namespace, selection, or local copy is unavailable.
    pub fn open_kv_selected<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<Arc<KvDatabase>>> {
        let mut open = self.lock_kv()?;
        self.require_kv_local_copy(scope, id)?;
        let registered = self.kv_catalog.lifecycle(scope, id)?.is_some();
        if !self.kv_catalog.register_selected(scope, id)? {
            return Ok(None);
        }
        let was_open = open.contains_key(&database_key(scope, id));
        let result = self.open_kv_copy(scope, id, &mut open, true);
        drop(open);
        if !registered || (!was_open && result.is_ok()) {
            self.changes.send_replace(());
        }
        result.map(Some)
    }

    fn open_kv_copy(
        &self,
        scope: &impl StorageNamespace,
        id: DatabaseId,
        open: &mut KvStores,
        provision: bool,
    ) -> io::Result<Arc<KvDatabase>> {
        let path = self.kv_copy_path(scope, id)?;
        let key = database_key(scope, id);
        let copy_key = kv_copy_key(scope, id);
        let retained = self.kv_retained(&copy_key)?;
        if retained != Some(true) {
            if !provision {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "KV content unavailable",
                ));
            }
            let marker = retirement_marker(&path);
            validate_replica_path(self.root.path(), &marker)?;
            if marker.try_exists()? {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "KV copy is retired",
                ));
            }
            if retained.is_none() {
                if path.try_exists()? {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "untracked KV copy",
                    ));
                }
                run(async {
                    self.kv_copies
                        .set(&copy_key, KvValue::Bool(false), None)
                        .await
                        .map_err(error)
                })?;
            }
            initialize_copy(self.root.path(), &path, |stage| {
                KvDatabase::open(stage).map(drop).map_err(error)
            })?;
        }
        if !fs::metadata(&path)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "KV copy is not a file",
            ));
        }
        if let Some(store) = open.get(&key) {
            return Ok(Arc::clone(store));
        }
        let store = Arc::new(KvDatabase::open_existing(path).map_err(error)?);
        if retained != Some(true) {
            run(async {
                self.kv_copies
                    .set(&copy_key, KvValue::Bool(true), None)
                    .await
                    .map_err(error)
            })?;
        }
        open.insert(key, Arc::clone(&store));
        Ok(store)
    }

    /// Retires deselected KV copies without touching SQL copies or recording Tombstones.
    ///
    /// # Errors
    /// Returns an error if the policy or a pending local copy cannot be reconciled.
    pub async fn reconcile_kv_selected_copies(
        &self,
        selected: &[(String, Id, DatabaseId)],
    ) -> io::Result<()> {
        match self.kv_local_copies.reconcile_selected(selected) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::Unsupported => {}
            Err(error) => return Err(error),
        }
        for (owner, app, id) in self.kv_local_copies.pending()? {
            let scope = CopyScope(owner, app);
            if self.kv_catalog.lifecycle(&scope, id)?.is_none() {
                self.kv_local_copies.complete(&scope, id)?;
            } else {
                self.remove_kv_local_copy(&scope, id).await?;
            }
        }
        Ok(())
    }

    /// Retires and removes only the managed KV copy.
    ///
    /// # Errors
    /// Returns an error if the Resource is unknown or local retirement fails.
    #[allow(
        clippy::future_not_send,
        reason = "Send is conditional on the namespace type"
    )]
    pub async fn remove_kv_local_copy<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<()> {
        let _cleanup = self.kv_cleanup.lock().await;
        let kv_path = self.kv_copy_path(scope, id)?;
        let key = database_key(scope, id);
        let kv = {
            let open = self.lock_kv()?;
            if self.kv_catalog.lifecycle(scope, id)?.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "unknown local KV resource",
                ));
            }
            self.kv_local_copies.retire(scope, id)?;
            open.get(&key).cloned()
        };
        if !self.kv_local_copies.pending()?.contains(&key) {
            return Ok(());
        }
        let kv_marker = retirement_marker(&kv_path);
        let kv_key = kv_copy_key(scope, id);
        let kv_retained = self.kv_retained(&kv_key)?;
        if let Some(kv) = kv {
            kv.retire_and_remove().await?;
        } else if kv_retained.is_some() {
            validate_replica_path(self.root.path(), &kv_marker)?;
            if kv_marker.try_exists()? {
                KvDatabase::remove_retired(&kv_path)?;
            } else if kv_path.try_exists()? {
                KvDatabase::open_existing(&kv_path)
                    .map_err(error)?
                    .retire_and_remove()
                    .await?;
            }
        }
        if kv_retained == Some(false) {
            remove_initializing_file(&kv_path.with_extension("initializing.redb"))?;
        }
        self.lock_kv()?.remove(&key);
        if kv_retained.is_some() {
            remove_initializing_file(&kv_marker)?;
            run(async { self.kv_copies.delete(&kv_key).await.map_err(error) })?;
        }
        self.kv_local_copies.complete(scope, id)
    }

    /// Opens a live SQL database copy.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace, catalog, local copy, or database is invalid or unavailable.
    ///
    /// # Panics
    ///
    /// Panics if an internal database copy path has no parent.
    pub fn open<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<Arc<Database>>> {
        self.require_local_copy(scope, id)?;
        let mut open = self
            .open
            .lock()
            .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
        self.require_local_copy(scope, id)?;
        if self.catalog.get(scope, id)?.is_none() {
            return Ok(None);
        }
        let key = database_key(scope, id);
        if let Some(database) = open.get(&key) {
            let database = Arc::clone(database);
            drop(open);
            return Ok(Some(database));
        }
        let path = self.copy_path(scope, id)?;
        if !path.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "database content unavailable",
            ));
        }
        let database = Arc::new(self.open_sql_replica(&path, false)?);
        self.local_copies.set_sql_initializing(scope, id, false)?;
        open.insert(key, Arc::clone(&database));
        drop(open);
        self.changes.send_replace(());
        Ok(Some(database))
    }
}

fn initialize_database(root: &Path, path: &Path) -> io::Result<()> {
    initialize_copy(root, path, |stage| {
        Database::open(stage)
            .map(drop)
            .map_err(|_error| io::Error::other("database initialization failed"))
    })
}

fn initialize_copy(
    root: &Path,
    path: &Path,
    initialize: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    if path.try_exists()? {
        return Ok(());
    }
    create_replica_parent(root, path)?;
    let parent = path.parent().expect("database path has parent");
    let staging = path.with_extension("initializing.redb");
    remove_initializing_file(&staging)?;
    initialize(&staging)?;
    File::open(&staging)?.sync_all()?;
    fs::rename(&staging, path)?;
    File::open(parent)?.sync_all()
}

fn remove_initializing_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => File::open(path.parent().expect("initializing path has parent"))?.sync_all(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn retirement_marker(path: &Path) -> PathBuf {
    let mut marker = path.as_os_str().to_owned();
    marker.push(".ofdb-retired");
    PathBuf::from(marker)
}

fn kv_copy_key(scope: &impl StorageNamespace, id: DatabaseId) -> String {
    format!(
        "kv-copy/{}/{}/{id}",
        scope.user_sub(),
        scope.application_id()
    )
}

fn database_key(scope: &impl StorageNamespace, id: DatabaseId) -> (String, Id, DatabaseId) {
    (scope.user_sub().to_owned(), scope.application_id(), id)
}

fn database_path(
    root: &Path,
    scope: &impl StorageNamespace,
    id: DatabaseId,
) -> io::Result<PathBuf> {
    resource_path(root, scope, id, "redb")
}

fn resource_path(
    root: &Path,
    scope: &impl StorageNamespace,
    id: DatabaseId,
    extension: &str,
) -> io::Result<PathBuf> {
    if scope.user_sub().is_empty()
        || matches!(scope.user_sub(), "." | "..")
        || !scope
            .user_sub()
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        || scope.application_id().is_nil()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid storage namespace",
        ));
    }
    let path = root
        .join("databases")
        .join(scope.user_sub())
        .join(scope.application_id().to_string())
        .join(format!("{id}.{extension}"));
    validate_replica_path(root, &path)?;
    Ok(path)
}

fn validate_replica_path(root: &Path, path: &Path) -> io::Result<()> {
    let relative = path.strip_prefix(root).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "database path escapes the Device Replica root",
        )
    })?;
    if !fs::symlink_metadata(root)?.is_dir() || root.canonicalize()? != root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Device Replica root is no longer available at its configured location",
        ));
    }
    let mut current = root.to_owned();
    for component in relative.components() {
        let Component::Normal(component) = component else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Device Replica path component",
            ));
        };
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Device Replica path must not contain symlinks",
                ));
            }
            Ok(metadata) if current != path && !metadata.is_dir() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Device Replica path parent is not a directory",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn create_replica_parent(root: &Path, path: &Path) -> io::Result<()> {
    validate_replica_path(root, path)?;
    let parent = path.parent().expect("database path has parent");
    let relative = parent.strip_prefix(root).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "database path escapes the Device Replica root",
        )
    })?;
    let mut current = root.to_owned();
    for component in relative.components() {
        let Component::Normal(component) = component else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Device Replica directory component",
            ));
        };
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Device Replica path contains a non-directory or symlink",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match fs::create_dir(&current) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error),
                }
                let metadata = fs::symlink_metadata(&current)?;
                if metadata.file_type().is_symlink() || !metadata.is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Device Replica path contains a non-directory or symlink",
                    ));
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{env, fs, io, path::Path, process, slice, time::Duration};

    use db::adapters::EmbeddedDatabase;
    use of_model::{
        id::Id,
        storage::{database_resource::DatabaseResource, namespace::StorageNamespace},
    };
    use ofdb_kv::Value as KvValue;
    use ofdb_sql::{Database, Row, SqlTranslator, history::SyncKey};
    use tokio::time::sleep;

    use crate::{database_catalog::DatabaseCatalog, database_runtime::DatabaseRuntime};

    struct Scope {
        subject: &'static str,
        application: Id,
    }

    impl StorageNamespace for Scope {
        fn user_sub(&self) -> &str {
            self.subject
        }

        fn application_id(&self) -> Id {
            self.application
        }
    }

    fn standalone_runtime(root: &Path) -> DatabaseRuntime {
        let replica_root = root.join("replicas");
        fs::create_dir_all(&replica_root).expect("test Replica root");
        DatabaseRuntime::new(root.join("control"), replica_root).expect("standalone runtime")
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn issued_sql_replica_rejects_replacement_root_with_original_subtree() {
        use std::future::{Future, ready};

        use ofdb_sql::history::{SessionConfig, SyncError, SyncTransport};

        #[derive(Default)]
        struct StopTransport(usize);

        impl SyncTransport for StopTransport {
            type Error = &'static str;

            fn send(&mut self, _frame: Vec<u8>) -> impl Future<Output = Result<(), Self::Error>> {
                self.0 += 1;
                ready(Err("stop after staging"))
            }

            fn receive(&mut self) -> impl Future<Output = Result<Vec<u8>, Self::Error>> {
                self.0 += 1;
                ready(Err("stop after staging"))
            }
        }

        let root = env::temp_dir().join(format!("replaced-sql-root-{}", Id::now_v7()));
        let runtime = standalone_runtime(&root);
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let (resource, sql) = runtime.create(&scope, None).expect("SQL Replica");
        let path = runtime
            .copy_path(&scope, resource.id)
            .expect("Replica path");
        let configured = root.join("replicas");
        let original = root.join("original");
        fs::rename(&configured, &original).expect("detach configured root");
        fs::create_dir(&configured).expect("replace root");
        fs::rename(original.join("databases"), configured.join("databases"))
            .expect("restore the original file and parent under the replacement root");
        assert!(path.is_file());

        let mut transport = StopTransport::default();
        let error = sql
            .serve_resource_history(&mut transport, &SessionConfig::default())
            .await
            .expect_err("replacement root must be rejected");
        assert!(
            matches!(error, SyncError::Staging(message) if message.contains("Device Replica root"))
        );
        assert_eq!(transport.0, 0);

        fs::rename(configured.join("databases"), original.join("databases"))
            .expect("return subtree");
        fs::remove_dir(&configured).expect("remove replacement root");
        fs::rename(original, configured).expect("restore original root");
        let _ = sql
            .serve_resource_history(&mut transport, &SessionConfig::default())
            .await;
        assert_eq!(transport.0, 1, "restored root permits staging and delivery");
        drop(sql);
        drop(runtime);
        fs::remove_dir_all(root).expect("remove test root");
    }

    fn shared_runtime(database: &EmbeddedDatabase, replica_root: &Path) -> DatabaseRuntime {
        fs::create_dir_all(replica_root).expect("test Replica root");
        DatabaseRuntime::with_shared_control(
            database.storage(),
            database.client(),
            replica_root.to_owned(),
        )
        .expect("shared-control runtime")
    }

    fn assert_creation_key_is_namespaced(
        runtime: &DatabaseRuntime,
        scope: &Scope,
        resource_id: Id,
    ) {
        let other_owner = Scope {
            subject: "other",
            application: scope.application,
        };
        assert_eq!(
            runtime.list(&other_owner).expect("isolated owner"),
            [] as [DatabaseResource; 0]
        );
        let other_application = Scope {
            subject: scope.subject,
            application: Id::now_v7(),
        };
        for foreign in [&other_owner, &other_application] {
            assert!(
                runtime
                    .get(foreign, resource_id)
                    .expect("scoped lookup")
                    .is_none()
            );
            assert!(
                !runtime
                    .delete(foreign, resource_id)
                    .expect("scoped deletion")
            );
            assert_ne!(
                runtime
                    .ensure(foreign, "create-once", None)
                    .expect("separate reservation")
                    .id,
                resource_id
            );
        }
    }

    async fn assert_retired_copy_reselection(
        root: &Path,
        replica_root: &Path,
        scope: &Scope,
        resource: &DatabaseResource,
    ) {
        let database = EmbeddedDatabase::open(root)
            .await
            .expect("restart retired host");
        let runtime = shared_runtime(&database, replica_root);
        runtime.open_existing(scope, resource.id).unwrap_err();
        assert_eq!(
            runtime.list(scope).expect("retained identity"),
            vec![resource.clone()]
        );
        runtime
            .reconcile_selected_copies(&[(
                scope.subject.to_owned(),
                scope.application,
                resource.id,
            )])
            .await
            .expect("reselect a fresh generation");
        let fresh = runtime
            .open_selected(scope, resource.id)
            .expect("fresh SQL")
            .expect("same resource identity");
        fresh
            .client()
            .execute_sql("SELECT * FROM notes", None)
            .await
            .unwrap_err();
        drop(fresh);
        drop(runtime);
        drop(database);
    }

    async fn create_independent_schemas(first: &Database, second: &Database) {
        first
            .client()
            .translate_and_execute(
                "CREATE TABLE first_table (id UUID PRIMARY KEY)",
                &SqlTranslator,
            )
            .await
            .expect("first schema persists");
        second
            .client()
            .translate_and_execute(
                "CREATE TABLE second_table (id UUID PRIMARY KEY)",
                &SqlTranslator,
            )
            .await
            .expect("second schema persists independently");
    }

    #[tokio::test]
    async fn independently_registered_database_stays_deleted_after_catalog_reconciliation() {
        let left = Database::in_memory();
        let right = Database::in_memory();
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let left_catalog =
            DatabaseCatalog::with_client(left.client()).expect("left Storage catalog");
        let (resource, pending) = left_catalog
            .reserve(&scope, "same-key", Some("left".into()))
            .expect("reserve independently on left");
        assert!(pending);
        let id = resource.id;
        left_catalog
            .finish_creation(&scope, id)
            .expect("left is ready");
        assert!(left_catalog.delete(&scope, id).expect("delete on left"));

        // The later independent creation has the greater Logical Row ID.
        sleep(Duration::from_millis(2)).await;
        let right_catalog =
            DatabaseCatalog::with_client(right.client()).expect("right Storage catalog");
        let (resource, pending) = right_catalog
            .reserve(&scope, "same-key", Some("right".into()))
            .expect("reserve independently on right");
        assert_eq!(resource.id, id);
        assert!(pending);
        right_catalog
            .finish_creation(&scope, id)
            .expect("right is ready");
        assert_eq!(right_catalog.list(&scope).expect("before sync"), [resource]);

        right
            .import_history(left.export_history().await.expect("left history"))
            .await
            .expect("reconcile independent catalog rows");
        assert!(
            right_catalog
                .is_tombstoned(&scope, id)
                .expect("read deletion")
        );
        assert_eq!(
            right_catalog.list(&scope).expect("list catalog"),
            [] as [DatabaseResource; 0]
        );
        left.import_history(right.export_history().await.expect("merged history"))
            .await
            .expect("return late registration to deleting peer");
        assert!(left_catalog.get(&scope, id).expect("left lookup").is_none());
        assert!(
            !right_catalog
                .register_selected(&scope, id)
                .expect("deny re-registration")
        );
    }

    #[tokio::test]
    async fn deletion_learned_before_registration_wins_against_later_history() {
        let source = Database::in_memory();
        let receiver = Database::in_memory();
        let late = Database::in_memory();
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let id = Id::now_v7();
        let source_catalog =
            DatabaseCatalog::with_client(source.client()).expect("source Storage catalog");
        source_catalog
            .apply_tombstone(&scope, id)
            .expect("learn deletion without registration");
        receiver
            .import_history(source.export_history().await.expect("deletion history"))
            .await
            .expect("receive deletion before registration");
        let receiver_catalog =
            DatabaseCatalog::with_client(receiver.client()).expect("receiver Storage catalog");
        assert!(
            !receiver_catalog
                .register_selected(&scope, id)
                .expect("deny local registration")
        );

        let late_catalog =
            DatabaseCatalog::with_client(late.client()).expect("late Storage catalog");
        assert!(
            late_catalog
                .register_selected(&scope, id)
                .expect("offline registration")
        );
        receiver
            .import_history(late.export_history().await.expect("registration history"))
            .await
            .expect("receive late registration");
        assert!(
            receiver_catalog
                .is_tombstoned(&scope, id)
                .expect("retained deletion")
        );
        assert!(
            receiver_catalog
                .get(&scope, id)
                .expect("read Resource")
                .is_none()
        );
        assert!(
            !receiver_catalog
                .register_selected(&scope, id)
                .expect("deny later provisioning")
        );
    }

    #[test]
    fn pull_opens_the_retained_copy_after_restart() {
        let root = env::temp_dir().join(format!("pull-standalone-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let runtime = standalone_runtime(&root);
        let resource = runtime
            .ensure(&scope, "first-upload", None)
            .expect("provision through authorized path");
        drop(runtime);

        let runtime = standalone_runtime(&root);
        let pull = runtime
            .open_existing_for_pull(&scope, resource.id)
            .expect("cold Pull lookup")
            .expect("retained Replica");
        let ordinary = runtime
            .open_existing(&scope, resource.id)
            .expect("ordinary open")
            .expect("live copy");
        assert!(std::sync::Arc::ptr_eq(&ordinary, &pull));
        drop(pull);
        drop(ordinary);
        drop(runtime);
        fs::remove_dir_all(root).expect("remove test data");
    }

    #[tokio::test]
    async fn pull_requires_existing_physical_sql_even_with_a_live_catalog_record() {
        let root = env::temp_dir().join(format!("pull-existing-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let database = EmbeddedDatabase::open(root.join("shared"))
            .await
            .expect("host");
        let shared_replica_root = root.with_extension("shared-replicas");
        for runtime in [
            standalone_runtime(&root.join("standalone")),
            shared_runtime(&database, &shared_replica_root),
        ] {
            let id = Id::now_v7();
            assert!(
                runtime
                    .catalog
                    .register_selected(&scope, id)
                    .expect("catalog-only fixture")
            );
            let changes = runtime.catalog_changes();
            assert!(
                runtime
                    .open_existing_for_pull(&scope, id)
                    .expect("read-only open")
                    .is_none()
            );
            assert!(!changes.has_changed().expect("watch remains open"));
            assert!(
                runtime
                    .get(&scope, id)
                    .expect("live catalog Resource")
                    .is_some()
            );
        }
        drop(database);
        fs::remove_dir_all(root).expect("remove test data");
    }

    #[test]
    fn creation_lookup_is_exact_namespaced_and_does_not_reserve() {
        let root = env::temp_dir().join(format!("creation-lookup-{}", Id::now_v7()));
        let runtime = standalone_runtime(&root);
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let label = Some("Same display name".to_owned());
        let (unrelated, _) = runtime
            .create(&scope, label.clone())
            .expect("unkeyed Resource");
        assert!(
            runtime
                .get_by_creation_key(&scope, "first-upload")
                .expect("missing key")
                .is_none()
        );
        assert_eq!(runtime.list(&scope).expect("no registration"), [unrelated]);
        let (reserved, initializing) = runtime
            .catalog
            .reserve(&scope, "first-upload", label.clone())
            .expect("reserve without completing creation");
        assert!(initializing);
        assert_eq!(
            runtime
                .get_by_creation_key(&scope, "first-upload")
                .expect_err("initializing key is unavailable")
                .kind(),
            io::ErrorKind::WouldBlock,
        );
        let keyed = runtime
            .ensure(&scope, "first-upload", label)
            .expect("keyed Resource");
        assert_eq!(keyed, reserved);
        assert_eq!(
            runtime
                .get_by_creation_key(&scope, "first-upload")
                .expect("lookup"),
            Some(keyed.clone())
        );
        for other in [
            Scope {
                subject: "different",
                ..scope
            },
            Scope {
                application: Id::now_v7(),
                ..scope
            },
        ] {
            assert!(
                runtime
                    .get_by_creation_key(&other, "first-upload")
                    .expect("private namespace")
                    .is_none()
            );
        }
        assert!(runtime.delete(&scope, keyed.id).expect("tombstone"));
        assert!(
            runtime
                .get_by_creation_key(&scope, "first-upload")
                .expect("tombstone not visible")
                .is_none()
        );
        drop(runtime);
        fs::remove_dir_all(root).expect("remove test data");
    }

    #[tokio::test]
    async fn creation_key_preserves_domain_identity_in_generated_catalog_rows() {
        let root = env::temp_dir().join(format!("catalog-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let database = EmbeddedDatabase::open(&root).await.expect("host");
        let replica_root = root.with_extension("replicas");
        let runtime = shared_runtime(&database, &replica_root);
        let resource = runtime
            .ensure(&scope, "create-once", Some("first".into()))
            .expect("reserve Resource");
        assert_eq!(resource.id.get_version_num(), 5);
        assert_eq!(
            runtime
                .ensure(&scope, "create-once", Some("ignored".into()))
                .expect("repeat reservation"),
            resource
        );

        let catalog = &database.database;
        let history = catalog.export_history().await.expect("catalog history");
        let mut tables = Vec::new();
        for unit in &history {
            let SyncKey::Row { table, row } = &unit.key;
            if matches!(table.as_str(), "namespaces" | "resources" | "databases") {
                assert_eq!(row.get_version_num(), 7, "{table} Logical Row identity");
                assert_ne!(*row, resource.id);
                tables.push(table.as_str());
            }
        }
        tables.sort_unstable();
        assert_eq!(tables, ["databases"]);

        let peer_root = root.with_extension("peer.redb");
        let peer = Database::open(&peer_root).expect("fresh peer catalog");
        peer.import_history(history)
            .await
            .expect("replicate catalog rows");
        let peer_catalog =
            DatabaseCatalog::with_client(peer.client()).expect("peer Storage catalog");
        assert_eq!(
            peer_catalog.list(&scope).expect("replicated Resource"),
            slice::from_ref(&resource)
        );
        assert_eq!(
            catalog.history_manifest().await.expect("source identities"),
            peer.history_manifest().await.expect("peer identities")
        );
        drop(peer_catalog);
        drop(peer);
        fs::remove_file(peer_root).expect("remove peer fixture");

        assert_creation_key_is_namespaced(&runtime, &scope, resource.id);
        assert!(
            runtime
                .delete(&scope, resource.id)
                .expect("delete Resource")
        );
        drop(runtime);
        drop(database);
        let database = EmbeddedDatabase::open(&root).await.expect("restart host");
        let runtime = shared_runtime(&database, &replica_root);
        assert!(
            runtime
                .is_tombstoned(&scope, resource.id)
                .expect("retained Tombstone")
        );
        assert_eq!(
            runtime.list(&scope).expect("deleted Resource not listed"),
            [] as [DatabaseResource; 0]
        );
        assert_eq!(
            runtime
                .ensure(&scope, "create-once", None)
                .expect_err("Tombstone blocks reservation")
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(
            runtime
                .open_selected(&scope, resource.id)
                .expect("Tombstone blocks Selection")
                .is_none()
        );
        drop(runtime);
        drop(database);
        fs::remove_dir_all(root).expect("remove fixture");
        fs::remove_dir_all(replica_root).expect("remove Replica root");
    }

    #[tokio::test]
    async fn shared_control_restarts_and_retires_separate_sql_and_kv_replicas() {
        let root = env::temp_dir().join(format!("shared-resource-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let replica_root = root.with_extension("replicas");
        let database = EmbeddedDatabase::open(&root).await.expect("host database");
        database
            .client()
            .execute_sql("CREATE TABLE control_probe (id UUID PRIMARY KEY)", None)
            .await
            .expect("explicit control schema");
        let runtime = shared_runtime(&database, &replica_root);
        let (resource, sql) = runtime
            .create(&scope, Some("saved".into()))
            .expect("resource");
        sql.client().execute_sql("CREATE TABLE notes (id UUID PRIMARY KEY, value TEXT); INSERT INTO notes (value) VALUES ('saved')", None).await.expect("SQL data");
        let kv = runtime
            .open_kv_selected(&scope, resource.id)
            .expect("KV store")
            .expect("selected store");
        kv.client()
            .set("saved", KvValue::Text("durable".into()), None)
            .await
            .expect("KV data");
        drop(kv);
        drop(sql);
        drop(runtime);
        drop(database);
        assert_eq!(
            fs::read_dir(&root).expect("layout before backup").count(),
            1
        );
        let restored = root.with_extension("restored");
        fs::create_dir(&restored).expect("restore directory");
        fs::rename(root.join("unified.redb"), restored.join("unified.redb"))
            .expect("restore only the database file");
        fs::remove_dir(root).expect("remove original directory");
        let root = restored;
        let database = EmbeddedDatabase::open(&root).await.expect("restart host");
        let runtime = shared_runtime(&database, &replica_root);
        let sql = runtime
            .open_existing(&scope, resource.id)
            .expect("retained SQL")
            .expect("resource");
        assert_eq!(
            sql.client()
                .execute_sql("SELECT value FROM notes", None)
                .await
                .expect("retained rows")[0]
                .rows
                .len(),
            1
        );
        let kv = runtime
            .open_kv_selected(&scope, resource.id)
            .expect("KV")
            .expect("retained resource");
        assert_eq!(
            kv.client().get("saved").await.expect("retained KV"),
            Some(KvValue::Text("durable".into()))
        );
        runtime
            .remove_local_copy(&scope, resource.id)
            .await
            .expect("retire resource");
        sql.client()
            .execute_sql("SELECT * FROM notes", None)
            .await
            .unwrap_err();
        assert_eq!(
            kv.client()
                .get("saved")
                .await
                .expect("SQL retirement leaves KV live"),
            Some(KvValue::Text("durable".into()))
        );
        runtime
            .remove_kv_local_copy(&scope, resource.id)
            .await
            .expect("retire KV only");
        kv.client().get("saved").await.unwrap_err();
        database
            .client()
            .execute_sql("SELECT * FROM control_probe", None)
            .await
            .expect("control plane survives retirement");

        assert!(root.join("unified.redb").is_file());
        assert_eq!(fs::read_dir(&root).expect("single file layout").count(), 1);
        assert!(replica_root.join("databases").is_dir());
        drop(kv);
        drop(sql);
        drop(runtime);
        drop(database);
        assert_retired_copy_reselection(&root, &replica_root, &scope, &resource).await;
        fs::remove_dir_all(root).expect("cleanup");
        fs::remove_dir_all(replica_root).expect("remove Replica root");
    }

    #[tokio::test]
    async fn selected_sql_initialization_survives_kv_first_admission_and_restart() {
        let root = env::temp_dir().join(format!("selected-initialization-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let id = Id::now_v7();
        let runtime = standalone_runtime(&root);
        drop(
            runtime
                .open_kv_selected(&scope, id)
                .expect("KV-first fresh admission")
                .expect("KV"),
        );
        assert!(runtime.get(&scope, id).expect("SQL lookup").is_none());
        drop(runtime);
        let runtime = standalone_runtime(&root);
        let owner = runtime
            .open_selected(&scope, id)
            .expect("durable fresh SQL intent")
            .expect("SQL");
        owner.client().execute_sql("CREATE TABLE records (id TEXT PRIMARY KEY); INSERT INTO records (id) VALUES ('persisted')", None).await.expect("commit selected SQL data");
        drop(owner);
        drop(runtime);
        let runtime = standalone_runtime(&root);
        let owner = runtime
            .open_selected(&scope, id)
            .expect("existing-only selected reopen")
            .expect("SQL");
        assert_eq!(
            owner
                .client()
                .execute_sql("SELECT id FROM records", None)
                .await
                .expect("selected records survive")[0]
                .rows[0]
                .values,
            vec![ofdb_sql::Value::Text("persisted".into())]
        );
        drop(owner);
        drop(runtime);
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn ordinary_sql_acknowledgement_consumes_selected_initialization_intent() {
        for ensure in [false, true] {
            let root = env::temp_dir().join(format!("selected-acknowledgement-{}", Id::now_v7()));
            let scope = Scope {
                subject: "owner",
                application: Id::now_v7(),
            };
            let source = standalone_runtime(&root.join("source"));
            let resource = source
                .ensure(&scope, "selected", None)
                .expect("remote logical resource");
            let target = root.join("target");
            let runtime = standalone_runtime(&target);
            assert!(
                runtime
                    .register_selected(&scope, resource.id)
                    .expect("register SQL selection")
            );
            let path = super::database_path(&target.join("replicas"), &scope, resource.id)
                .expect("selected copy path");
            super::create_replica_parent(&target.join("replicas"), &path)
                .expect("create replica parent");
            drop(
                Database::open(&path)
                    .expect("simulate published SQL before initialization acknowledgement"),
            );
            if ensure {
                assert_eq!(
                    runtime
                        .ensure(&scope, "selected", None)
                        .expect("acknowledge published copy"),
                    resource
                );
            } else {
                drop(
                    runtime
                        .open_existing(&scope, resource.id)
                        .expect("acknowledge published copy")
                        .expect("SQL"),
                );
            }
            drop(runtime);
            fs::remove_file(&path).expect("lose closed acknowledged content");
            let runtime = standalone_runtime(&target);
            assert!(
                runtime.open_selected(&scope, resource.id).is_err(),
                "acknowledgement cannot leave reusable initialization intent"
            );
            assert!(
                !path.exists(),
                "selected reopen cannot replace acknowledged content"
            );
            drop(runtime);
            drop(source);
            fs::remove_dir_all(root).expect("remove fixture");
        }
    }

    #[tokio::test]
    async fn owner_cleanup_retires_interrupted_initialization_after_restart() {
        for content in ["staging", "published", "corrupt-published"] {
            let root = env::temp_dir().join(format!("initializing-cleanup-{}", Id::now_v7()));
            let scope = Scope {
                subject: "owner",
                application: Id::now_v7(),
            };
            let runtime = standalone_runtime(&root);
            let (resource, initializing) = runtime
                .catalog
                .reserve(&scope, "interrupted", None)
                .expect("durable creation intent");
            assert!(initializing);
            let path = super::database_path(&root.join("replicas"), &scope, resource.id)
                .expect("content path");
            fs::create_dir_all(path.parent().expect("content directory"))
                .expect("interrupted initialization creates its content directory");
            let stage = path.with_extension("initializing.redb");
            fs::write(&stage, b"interrupted staging bytes").expect("interrupted staging");
            if content == "published" {
                drop(Database::open(&path).expect("published but not acknowledged"));
            } else if content == "corrupt-published" {
                fs::write(&path, b"interrupted published bytes")
                    .expect("corrupt unacknowledged content");
            }
            assert!(
                runtime
                    .open_selected(&scope, resource.id)
                    .expect("not publicly ready")
                    .is_none()
            );
            assert!(
                runtime
                    .get(&scope, resource.id)
                    .expect("public lookup")
                    .is_none()
            );
            drop(runtime);
            let runtime = standalone_runtime(&root);
            runtime
                .remove_owner_copies("owner")
                .await
                .expect("retire initializing intent");
            assert!(!path.exists());
            assert!(!stage.exists());
            runtime.ensure(&scope, "interrupted", None).unwrap_err();
            drop(runtime);
            let runtime = standalone_runtime(&root);
            runtime
                .remove_owner_copies("owner")
                .await
                .expect("idempotent cleanup retry");
            runtime
                .reconcile_selected_copies(&[])
                .await
                .expect("no permanently pending cleanup");
            runtime.activate_owner("owner").expect("owner reactivation");
            assert!(
                runtime.ensure(&scope, "interrupted", None).is_err(),
                "per-resource retirement survives owner activation"
            );
            assert!(
                runtime
                    .get(&scope, resource.id)
                    .expect("still not ready")
                    .is_none()
            );
            drop(runtime);
            fs::remove_dir_all(root).expect("remove fixture");
        }
    }

    #[tokio::test]
    async fn local_copy_retirement_fences_stale_handles_when_reselection_reuses_paths() {
        let root = env::temp_dir().join(format!("database-retirement-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let runtime = standalone_runtime(&root);
        let (retired, handle) = runtime.create(&scope, None).expect("managed local copy");
        let (unrelated, other_handle) = runtime.create(&scope, None).expect("unrelated copy");
        let selected = [(scope.subject.to_owned(), scope.application, retired.id)];
        let kv = runtime
            .open_kv_selected(&scope, retired.id)
            .expect("KV copy")
            .expect("KV owner");
        kv.client()
            .set("old", KvValue::Integer(1), None)
            .await
            .expect("KV source");
        runtime
            .reconcile_selected_copies(&selected)
            .await
            .expect("observe trusted selection without a peer");
        runtime
            .reconcile_selected_copies(&[])
            .await
            .expect("learned deselection retires managed copy");
        assert!(
            handle
                .client()
                .translate_and_execute("CREATE TABLE denied (id UUID PRIMARY KEY)", &SqlTranslator)
                .await
                .is_err(),
            "old owner handle is revoked"
        );
        assert_eq!(
            kv.client()
                .get("old")
                .await
                .expect("KV unaffected by SQL deselection"),
            Some(KvValue::Integer(1))
        );
        runtime
            .reconcile_kv_selected_copies(&selected)
            .await
            .expect("observe KV selection");
        runtime
            .reconcile_kv_selected_copies(&[])
            .await
            .expect("deselect KV");
        assert!(
            kv.client().get("old").await.is_err(),
            "issued KV client revoked"
        );
        let old_path =
            super::database_path(&root.join("replicas"), &scope, retired.id).expect("old path");
        assert!(!old_path.exists());
        assert!(
            !runtime
                .kv_copy_path(&scope, retired.id)
                .expect("KV path")
                .exists()
        );
        runtime.open(&scope, retired.id).unwrap_err();
        runtime.open_selected(&scope, retired.id).unwrap_err();
        runtime.open_kv_selected(&scope, retired.id).unwrap_err();
        assert!(
            !runtime
                .is_tombstoned(&scope, retired.id)
                .expect("not global deletion")
        );
        drop(other_handle);
        drop(runtime);
        let reopened = standalone_runtime(&root);
        reopened.open(&scope, retired.id).unwrap_err();
        reopened
            .remove_local_copy(&scope, retired.id)
            .await
            .expect("completed retry is idempotent");
        reopened
            .reconcile_selected_copies(&selected)
            .await
            .expect("causally later trusted selection");
        let fresh = reopened
            .open_selected(&scope, retired.id)
            .expect("fresh copy generation")
            .expect("stable resource ID");
        fresh
            .client()
            .translate_and_execute("CREATE TABLE fresh (id UUID PRIMARY KEY)", &SqlTranslator)
            .await
            .expect("fresh generation works");
        assert!(handle.retire_and_remove().await.is_err());
        drop(handle);
        drop(fresh);
        reopened
            .reconcile_kv_selected_copies(&selected)
            .await
            .expect("reselect KV independently");
        let fresh_kv = reopened
            .open_kv_selected(&scope, retired.id)
            .expect("fresh KV")
            .expect("same Resource ID");
        assert!(
            reopened
                .kv_copy_path(&scope, retired.id)
                .expect("KV path")
                .is_file()
        );
        assert!(
            kv.client()
                .set("old", KvValue::Integer(2), None)
                .await
                .is_err()
        );
        assert_eq!(
            fresh_kv.client().get("old").await.expect("read fresh KV"),
            None
        );
        drop(fresh_kv);
        drop(kv);
        assert!(
            reopened
                .open(&scope, unrelated.id)
                .expect("unrelated restart")
                .is_some()
        );
        drop(reopened);
        let restarted = standalone_runtime(&root);
        assert!(
            restarted
                .open(&scope, retired.id)
                .expect("stale retirement must not fence the replacement")
                .is_some()
        );
        drop(restarted);
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[tokio::test]
    async fn transfer_cleanup_covers_created_copies_but_preserves_other_owner() {
        let root = env::temp_dir().join(format!("owner-cleanup-{}", Id::now_v7()));
        let scope = Scope {
            subject: "old",
            application: Id::now_v7(),
        };
        let other = Scope {
            subject: "other",
            application: scope.application,
        };
        let runtime = standalone_runtime(&root);
        let (old, old_handle) = runtime
            .create(&scope, None)
            .expect("created unselected old-owner copy");
        let (unrelated, other_handle) = runtime.create(&other, None).expect("other owner copy");
        runtime
            .remove_owner_copies("old")
            .await
            .expect("all covered old-owner copies retired");
        runtime.open(&scope, old.id).unwrap_err();
        old_handle
            .client()
            .translate_and_execute("CREATE TABLE denied (id UUID PRIMARY KEY)", &SqlTranslator)
            .await
            .unwrap_err();
        assert!(
            runtime
                .open(&other, unrelated.id)
                .expect("other owner survives")
                .is_some()
        );
        assert_eq!(runtime.list(&scope).expect("catalog preserved"), vec![old]);
        assert!(
            runtime.create(&scope, None).is_err(),
            "learned old-owner fence denies new catalog admission"
        );
        drop(runtime);
        let restarted = standalone_runtime(&root);
        assert!(
            restarted.create(&scope, None).is_err(),
            "owner fence survives restart"
        );
        drop(restarted);
        drop(old_handle);
        drop(other_handle);
        fs::remove_dir_all(root).expect("cleanup fixture");
    }

    #[tokio::test]
    async fn kv_retirement_failure_keeps_sql_live_and_retries_after_restart() {
        let root = env::temp_dir().join(format!("phase-retry-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let runtime = standalone_runtime(&root);
        let (resource, sql) = runtime.create(&scope, None).expect("SQL copy");
        let sql_path = super::database_path(&root.join("replicas"), &scope, resource.id)
            .expect("dedicated SQL path");
        let kv_path = runtime.kv_copy_path(&scope, resource.id).expect("KV path");
        drop(
            runtime
                .open_kv_selected(&scope, resource.id)
                .expect("first KV open")
                .expect("KV owner"),
        );
        drop(sql);
        drop(runtime);
        let foreign_kv =
            ofdb_kv::Database::open_existing(&kv_path).expect("separately issued native owner");
        let runtime = standalone_runtime(&root);
        let sql = runtime
            .open_existing(&scope, resource.id)
            .expect("reopen SQL")
            .expect("SQL owner");
        runtime
            .reconcile_kv_selected_copies(&[("owner".into(), scope.application, resource.id)])
            .await
            .expect("observe");
        runtime
            .reconcile_kv_selected_copies(&[])
            .await
            .expect_err("KV live native owner prevents completion");
        assert!(sql_path.exists());
        assert!(
            kv_path.exists(),
            "failed KV retirement does not remove the copy"
        );
        runtime.open_kv_existing(&scope, resource.id).unwrap_err();
        sql.client()
            .translate_and_execute("CREATE TABLE allowed (id UUID PRIMARY KEY)", &SqlTranslator)
            .await
            .expect("SQL stays live");
        runtime
            .reconcile_kv_selected_copies(&[("owner".into(), scope.application, resource.id)])
            .await
            .expect_err("reselection while KV cleanup is pending");
        runtime
            .reconcile_kv_selected_copies(&[])
            .await
            .expect_err("newer deselection wins pending reselection");
        drop(sql);
        drop(runtime);
        drop(foreign_kv);
        let reopened = standalone_runtime(&root);
        reopened.open_kv_existing(&scope, resource.id).unwrap_err();
        reopened
            .reconcile_kv_selected_copies(&[])
            .await
            .expect("owner-only retry completes remaining phase");
        assert!(!kv_path.exists());
        assert!(
            reopened.open_kv_existing(&scope, resource.id).is_err(),
            "pending reselection cancelled by newer deselection cannot reactivate"
        );
        reopened
            .reconcile_kv_selected_copies(&[("owner".into(), scope.application, resource.id)])
            .await
            .expect("later selection after retry");
        let fresh = reopened
            .open_kv_selected(&scope, resource.id)
            .expect("fresh KV generation")
            .expect("KV");
        fresh
            .client()
            .set("new", KvValue::Integer(2), None)
            .await
            .expect("new generation usable");
        drop(fresh);
        drop(reopened);
        fs::remove_dir_all(root).expect("fixture cleanup");
    }

    #[test]
    fn selected_resource_provisions_matching_id_without_reviving_tombstones() {
        let root = env::temp_dir().join(format!(
            "database-runtime-selected-{}-{}",
            process::id(),
            Id::now_v7()
        ));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let id = Id::now_v7();
        let runtime = standalone_runtime(&root);
        assert!(
            runtime
                .open(&scope, id)
                .expect("unprovisioned resource lookup succeeds")
                .is_none()
        );
        let database = runtime
            .open_selected(&scope, id)
            .expect("selected resource opens")
            .expect("selected resource is provisioned");
        assert_eq!(
            runtime
                .list(&scope)
                .expect("catalog lists selected resource")[0]
                .id,
            id
        );
        assert!(runtime.delete(&scope, id).expect("resource tombstones"));
        assert!(
            runtime
                .open_selected(&scope, id)
                .expect("tombstoned resource lookup succeeds")
                .is_none()
        );
        drop(database);
        drop(runtime);
        fs::remove_dir_all(root).expect("test databases are removed");
    }

    #[test]
    fn learned_kv_tombstone_blocks_late_selection_without_blocking_sql() {
        let root = env::temp_dir().join(format!("learned-kv-deletion-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let id = Id::now_v7();
        let runtime = standalone_runtime(&root);
        runtime
            .apply_kv_tombstone(&scope, id)
            .expect("learn deletion before registration");
        runtime
            .apply_kv_tombstone(&scope, id)
            .expect("repeat deletion");
        drop(runtime);

        let runtime = standalone_runtime(&root);
        assert!(
            runtime
                .is_kv_tombstoned(&scope, id)
                .expect("tombstone survives restart")
        );
        assert!(runtime.get_kv(&scope, id).expect("KV lookup").is_none());
        assert!(
            runtime
                .open_kv_selected(&scope, id)
                .expect("late KV selection")
                .is_none()
        );
        assert!(
            runtime
                .open_selected(&scope, id)
                .expect("SQL selection")
                .is_some()
        );
        assert!(!runtime.kv_copy_path(&scope, id).expect("KV path").exists());
        drop(runtime);
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn selected_kv_does_not_recreate_a_missing_retained_copy() {
        let root = env::temp_dir().join(format!("missing-kv-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let runtime = standalone_runtime(&root);
        let (resource, sql) = runtime.create(&scope, None).expect("SQL owner");
        let path = runtime.kv_copy_path(&scope, resource.id).expect("KV path");
        assert_eq!(
            runtime.list_kv(&scope).expect("KV catalog"),
            [] as [DatabaseResource; 0]
        );
        assert!(!path.exists(), "catalog reads do not provision KV");
        drop(
            runtime
                .open_kv_selected(&scope, resource.id)
                .expect("first KV admission")
                .expect("KV owner"),
        );
        assert!(path.is_file());
        let replica_root = root.join("replicas");
        let detached = root.join("detached");
        fs::rename(&replica_root, &detached).expect("simulate unavailable volume");
        assert_eq!(
            runtime
                .open_kv_selected(&scope, resource.id)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        assert!(
            !replica_root.exists(),
            "the runtime must not replace an unavailable root"
        );
        fs::rename(detached, replica_root).expect("restore configured volume");
        fs::remove_file(&path).expect("simulate loss of the retained KV file");
        assert_eq!(
            runtime
                .open_kv_selected(&scope, resource.id)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        drop(sql);
        drop(runtime);
        let runtime = standalone_runtime(&root);
        assert_eq!(
            runtime
                .open_kv_selected(&scope, resource.id)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        assert!(
            !path.exists(),
            "a retained copy is not recreated on restart"
        );
        drop(runtime);
        fs::remove_dir_all(root).expect("cleanup fixture");
    }

    #[tokio::test]
    async fn a_kv_catalog_entry_does_not_mean_this_device_has_a_copy() {
        let root = env::temp_dir().join(format!("kv-capability-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let left = EmbeddedDatabase::open(root.join("left"))
            .await
            .expect("source control store");
        let source = shared_runtime(&left, &root.join("left-root"));
        let (resource, kv) = source.create_kv(&scope, None).expect("create KV");
        assert_eq!(
            source.list(&scope).expect("SQL catalog"),
            [] as [DatabaseResource; 0]
        );
        let right = EmbeddedDatabase::open(root.join("right"))
            .await
            .expect("target control store");
        let target_root = root.join("right-root");
        let target = shared_runtime(&right, &target_root);
        right
            .database
            .import_history(
                left.database
                    .export_history()
                    .await
                    .expect("share catalog history"),
            )
            .await
            .expect("learn KV catalog");
        assert_eq!(
            target
                .list_kv(&scope)
                .expect("target KV catalog")
                .as_slice(),
            std::slice::from_ref(&resource)
        );
        assert_eq!(
            target.list(&scope).expect("target SQL catalog"),
            [] as [DatabaseResource; 0]
        );
        assert!(
            !target
                .kv_copy_path(&scope, resource.id)
                .expect("KV path")
                .exists()
        );
        assert_eq!(
            target
                .open_kv_existing(&scope, resource.id)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        let copy = target
            .open_kv_selected(&scope, resource.id)
            .expect("first authorized target open")
            .expect("KV owner");
        assert!(
            target
                .kv_copy_path(&scope, resource.id)
                .expect("KV path")
                .is_file()
        );
        drop(copy);
        drop(target);
        drop(right);
        drop(kv);
        drop(source);
        drop(left);
        fs::remove_dir_all(root).expect("cleanup fixture");
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "KV commit and rollback consume and drop their transactions"
    )]
    #[tokio::test]
    async fn kv_replica_persists_across_runtime_reopen_and_deleted_resources_stay_tombstoned() {
        let root = env::temp_dir().join(format!(
            "database-runtime-kv-{}-{}",
            process::id(),
            Id::now_v7()
        ));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let runtime = standalone_runtime(&root);
        let (resource, kv_store) = runtime
            .create_kv(&scope, Some("KV".into()))
            .expect("KV creates");
        let mut transaction = kv_store
            .client()
            .transaction()
            .await
            .expect("KV transaction opens");
        transaction
            .set("key", KvValue::Blob(vec![1, 2, 3]), None)
            .await
            .expect("KV value writes");
        transaction.commit().await.expect("KV value commits");
        drop(kv_store);
        drop(runtime);

        let runtime = standalone_runtime(&root);
        let kv_store = runtime
            .open_kv_existing(&scope, resource.id)
            .expect("persisted KV Replica opens")
            .expect("resource remains selected");
        let mut transaction = kv_store
            .client()
            .transaction()
            .await
            .expect("reopened KV transaction opens");
        assert_eq!(
            transaction.get("key").await.expect("KV value reads"),
            Some(KvValue::Blob(vec![1, 2, 3]))
        );
        transaction
            .rollback()
            .await
            .expect("read transaction rolls back");
        assert!(
            runtime
                .delete_kv(&scope, resource.id)
                .expect("resource tombstones")
        );
        let sql = runtime
            .open_selected(&scope, resource.id)
            .expect("SQL selection")
            .expect("independent SQL");
        assert!(
            !runtime
                .is_tombstoned(&scope, resource.id)
                .expect("SQL is not tombstoned")
        );
        drop(sql);
        drop(kv_store);
        drop(runtime);

        let runtime = standalone_runtime(&root);
        assert!(
            runtime
                .is_kv_tombstoned(&scope, resource.id)
                .expect("KV tombstone persists")
        );
        assert!(
            runtime
                .get(&scope, resource.id)
                .expect("SQL survives")
                .is_some()
        );
        assert!(
            runtime
                .open_kv_selected(&scope, resource.id)
                .expect("tombstoned KV lookup succeeds")
                .is_none()
        );
        drop(runtime);
        fs::remove_dir_all(root).expect("test databases are removed");
    }

    #[tokio::test]
    async fn resources_open_independent_durable_engines() {
        let root = env::temp_dir().join(format!(
            "database-runtime-{}-{}",
            process::id(),
            Id::now_v7()
        ));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let runtime = standalone_runtime(&root);
        let (first, first_db) = runtime
            .create(&scope, Some("db".into()))
            .expect("first database creates");
        let (second, second_db) = runtime
            .create(&scope, Some("db".into()))
            .expect("second database creates");
        assert_ne!(first.id, second.id);
        create_independent_schemas(&first_db, &second_db).await;
        drop(runtime);
        drop(first_db);
        drop(second_db);

        let runtime = standalone_runtime(&root);
        let other_subject = Scope {
            subject: "other",
            ..scope
        };
        assert!(
            runtime
                .open(&other_subject, first.id)
                .expect("foreign namespace lookup succeeds")
                .is_none()
        );
        let other_application = Scope {
            application: Id::now_v7(),
            ..scope
        };
        assert!(
            runtime
                .open(&other_application, first.id)
                .expect("foreign Application lookup succeeds")
                .is_none()
        );
        let first_db = runtime
            .open(&scope, first.id)
            .expect("first database opens")
            .expect("first catalog record exists");
        let second_db = runtime
            .open(&scope, second.id)
            .expect("second database opens")
            .expect("second catalog record exists");
        assert_eq!(
            first_db
                .client()
                .execute_sql("SELECT id FROM first_table", None)
                .await
                .expect("first table survives restart")[0]
                .rows,
            [] as [Row; 0]
        );
        second_db
            .client()
            .execute_sql("SELECT id FROM first_table", None)
            .await
            .unwrap_err();
        assert_eq!(
            second_db
                .client()
                .execute_sql("SELECT id FROM second_table", None)
                .await
                .expect("second table survives restart")[0]
                .rows,
            [] as [Row; 0]
        );
        assert!(
            runtime
                .delete(&scope, first.id)
                .expect("first database deletes")
        );
        assert!(
            runtime
                .open(&scope, first.id)
                .expect("deleted database lookup succeeds")
                .is_none()
        );
        assert_eq!(
            first_db
                .client()
                .execute_sql("SELECT id FROM first_table", None)
                .await
                .expect("an already-issued handle remains usable")[0]
                .rows,
            [] as [Row; 0]
        );

        drop(runtime);
        drop(first_db);
        drop(second_db);
        fs::remove_dir_all(root).expect("test databases are removed");
    }

    #[tokio::test]
    async fn shared_catalog_reopens_sql_from_the_configured_replica_root() {
        let root = env::temp_dir().join(format!("device-replica-root-{}", Id::now_v7()));
        let control = root.join("node");
        let replica_root = root.join("device-replicas");
        fs::create_dir_all(&replica_root).expect("configured Replica root");
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let host = EmbeddedDatabase::open(&control).await.expect("Node host");
        let runtime = DatabaseRuntime::with_shared_control(
            host.storage(),
            host.client(),
            replica_root.clone(),
        )
        .expect("runtime uses separate content root");
        let (resource, database) = runtime
            .create(&scope, Some("saved".into()))
            .expect("Resource");
        database
            .client()
            .execute_sql(
                "CREATE TABLE notes (id UUID PRIMARY KEY, value TEXT); INSERT INTO notes (value) VALUES ('saved')",
                None,
            )
            .await
            .expect("write SQL content");
        let replica = replica_root
            .join("databases")
            .join(scope.subject)
            .join(scope.application.to_string())
            .join(format!("{}.redb", resource.id));
        assert!(
            replica.is_file(),
            "SQL content uses the configured Device root"
        );

        drop(database);
        drop(runtime);
        drop(host);
        let host = EmbeddedDatabase::open(&control)
            .await
            .expect("restart Node host");
        let runtime = DatabaseRuntime::with_shared_control(
            host.storage(),
            host.client(),
            replica_root.clone(),
        )
        .expect("restart runtime");
        let database = runtime
            .open_existing(&scope, resource.id)
            .expect("open retained SQL")
            .expect("catalog entry");
        assert_eq!(
            database
                .client()
                .execute_sql("SELECT value FROM notes", None)
                .await
                .expect("read retained SQL")[0]
                .rows
                .len(),
            1
        );
        runtime
            .remove_local_copy(&scope, resource.id)
            .await
            .expect("retire local Replica");
        assert!(!replica.exists(), "retirement removes the canonical path");
        database
            .client()
            .execute_sql("CREATE TABLE denied (id UUID PRIMARY KEY)", None)
            .await
            .expect_err("retired handles cannot write");
        drop(database);
        drop(runtime);
        drop(host);
        fs::remove_dir_all(root).expect("remove test state");
    }
}
