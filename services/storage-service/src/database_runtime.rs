use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use of_model::{
    id::Id,
    storage::{
        database_resource::{DatabaseId, DatabaseResource},
        namespace::StorageNamespace,
    },
};
use ofdb_kv::Database as KvDatabase;
use ofdb_sql::{Client as SqlClient, Database, SharedDatabase as SqlSharedDatabase};
use tokio::sync::{Mutex as AsyncMutex, watch};

use crate::{
    database_catalog::DatabaseCatalog,
    local_copy::{CopyScope, LocalCopyPolicy},
    persistence::error,
};

type DatabaseKey = (String, Id, DatabaseId);
type KvStores = BTreeMap<DatabaseKey, Arc<KvDatabase>>;

pub struct DatabaseRuntime {
    root: PathBuf,
    shared: Option<SqlSharedDatabase>,
    catalog: DatabaseCatalog,
    local_copies: LocalCopyPolicy,
    open: Mutex<BTreeMap<DatabaseKey, Arc<Database>>>,
    kv_open: Mutex<KvStores>,
    cleanup: AsyncMutex<()>,
    changes: watch::Sender<()>,
}

impl fmt::Debug for DatabaseRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatabaseRuntime").finish_non_exhaustive()
    }
}

impl DatabaseRuntime {
    /// Opens a standalone database runtime.
    ///
    /// # Errors
    ///
    /// Returns an error if the catalog cannot be opened or initialized.
    pub fn new(root: PathBuf) -> io::Result<Self> {
        let catalog = DatabaseCatalog::new(root.clone())?;
        let local_copies = LocalCopyPolicy::new(root.join("database-local-copies.json"));
        Ok(Self {
            root,
            shared: None,
            catalog,
            local_copies,
            open: Mutex::new(BTreeMap::new()),
            kv_open: Mutex::new(BTreeMap::new()),
            cleanup: AsyncMutex::new(()),
            changes: watch::channel(()).0,
        })
    }

    /// Keeps the catalog, SQL resources, KV resources and local copy policy in one host.
    ///
    /// # Errors
    ///
    /// Returns an error if the shared local copy policy cannot be opened.
    pub fn with_shared(storage: SqlSharedDatabase, client: SqlClient) -> io::Result<Self> {
        let policy =
            KvDatabase::open_shared(&storage, "storage-database-copy-policy").map_err(error)?;
        Ok(Self {
            root: PathBuf::new(),
            shared: Some(storage),
            catalog: DatabaseCatalog::with_client(client),
            local_copies: LocalCopyPolicy::with_store(policy.client()),
            open: Mutex::new(BTreeMap::new()),
            kv_open: Mutex::new(BTreeMap::new()),
            cleanup: AsyncMutex::new(()),
            changes: watch::channel(()).0,
        })
    }

    fn resource_namespace(
        &self,
        scope: &impl StorageNamespace,
        id: DatabaseId,
    ) -> io::Result<String> {
        database_path(&self.root, scope, id)?;
        let namespace = Id::new_v5(&scope.application_id(), scope.user_sub().as_bytes());
        Ok(format!(
            "storage-database:{namespace}:{id}:{}",
            self.local_copies.generation(scope, id)?
        ))
    }

    fn shared_sql(&self, scope: &impl StorageNamespace, id: DatabaseId) -> io::Result<Database> {
        Database::open_shared(
            self.shared.as_ref().expect("shared backend selected"),
            &self.resource_namespace(scope, id)?,
        )
        .map_err(error)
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
        let resource = self.catalog.create(scope, name)?;
        let path = self.copy_path(scope, resource.id)?;
        let database = if self.shared.is_some() {
            self.shared_sql(scope, resource.id)
        } else {
            fs::create_dir_all(path.parent().expect("copy path has parent"))
                .and_then(|()| Database::open(&path).map_err(io::Error::other))
        };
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
        let (resource, initializing) = self.catalog.reserve(scope, key, name)?;
        self.require_local_copy(scope, resource.id)?;
        let path = self.copy_path(scope, resource.id)?;
        if self.shared.is_none() && !initializing && !path.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "database content unavailable",
            ));
        }
        if initializing && self.shared.is_none() {
            initialize_database(&path)?;
        }
        let key = database_key(scope, resource.id);
        if let Entry::Vacant(entry) = open.entry(key) {
            let database = if self.shared.is_some() {
                self.shared_sql(scope, resource.id)?
            } else {
                Database::open_existing(&path)
                    .map_err(|_error| io::Error::other("database unavailable"))?
            };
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
        if self.shared.is_none() && !self.copy_path(scope, id)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "database content unavailable",
            ));
        }
        self.open(scope, id)
    }

    /// Opens a live, provisioned SQL copy without registering, initializing, or updating it.
    /// A standalone copy must already have an open owner in this runtime.
    /// # Errors
    /// Returns an error for an invalid namespace, fenced copy, or storage failure.
    pub fn open_existing_for_pull<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<Arc<Database>>> {
        self.open_provisioned(scope, id, false)
    }

    /// Opens an existing SQL copy for receipt lookup, including after a standalone restart.
    /// A cold standalone open updates the Redb header but does not change logical data.
    /// # Errors
    /// Returns an error for a fenced copy or storage failure.
    pub fn open_existing_for_receipt<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<Arc<Database>>> {
        self.open_provisioned(scope, id, true)
    }

    fn open_provisioned<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
        allow_cold_open: bool,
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
        let Some(host) = &self.shared else {
            // A cold Redb writer open updates the file header. The read-only handle would
            // prevent an ordinary writer from opening the same file while Pull is active.
            let path = self.copy_path(scope, id)?;
            if !path.try_exists()? {
                return Ok(None);
            }
            if let Some(database) = open.get(&key) {
                return Ok(Some(Arc::clone(database)));
            }
            if !allow_cold_open {
                return Ok(None);
            }
            let database = Arc::new(Database::open_existing(path).map_err(error)?);
            open.insert(key, Arc::clone(&database));
            return Ok(Some(database));
        };
        let database = Database::open_shared_existing(host, &self.resource_namespace(scope, id)?)
            .map_err(error)?;
        Ok(database
            .map(|database| Arc::clone(open.entry(key).or_insert_with(|| Arc::new(database)))))
    }

    /// Lists live database Resources in `scope`.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog cannot be read.
    pub fn list<S: StorageNamespace>(&self, scope: &S) -> io::Result<Vec<DatabaseResource>> {
        self.catalog.list(scope)
    }

    pub fn inventory<S: StorageNamespace>(
        &self,
        scope: &S,
    ) -> io::Result<Vec<(DatabaseResource, Option<bool>)>> {
        self.catalog.inventory(scope)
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

    /// Deletes a database Resource and evicts its open handles.
    ///
    /// # Errors
    ///
    /// Returns an error if the catalog or runtime locks cannot be updated.
    pub fn delete<S: StorageNamespace>(&self, scope: &S, id: DatabaseId) -> io::Result<bool> {
        let mut open = self
            .open
            .lock()
            .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
        let deleted = self.catalog.delete(scope, id)?;
        if deleted {
            self.evict(scope, id, &mut open)?;
            self.changes.send_replace(());
        }
        drop(open);
        Ok(deleted)
    }

    /// Applies a deletion Tombstone and evicts open handles.
    ///
    /// # Errors
    ///
    /// Returns an error if the catalog or runtime locks cannot be updated.
    pub fn apply_tombstone<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<()> {
        let mut open = self
            .open
            .lock()
            .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
        let deleted = self.catalog.is_tombstoned(scope, id)?;
        self.catalog.apply_tombstone(scope, id)?;
        self.evict(scope, id, &mut open)?;
        if !deleted {
            self.changes.send_replace(());
        }
        drop(open);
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

    fn evict<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
        open: &mut BTreeMap<DatabaseKey, Arc<Database>>,
    ) -> io::Result<()> {
        let key = database_key(scope, id);
        open.remove(&key);
        self.kv_open
            .lock()
            .map_err(|_error| io::Error::other("database KV runtime lock poisoned"))?
            .remove(&key);
        Ok(())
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
        database_path(&self.root, scope, id)?;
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
        database_path(&self.root, scope, id)?;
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
        if let Some(storage) = &self.shared {
            let name = self.resource_namespace(scope, id)?;
            for kind in ["sql", "kv"] {
                match storage.namespace(&format!("{kind}:{name}")) {
                    Err(error) if error.kind() == io::ErrorKind::PermissionDenied => continue,
                    Err(error) => return Err(error),
                    Ok(_) => {}
                }
                if kind == "sql" {
                    self.shared_sql(scope, id)?.retire_and_remove().await?;
                } else {
                    KvDatabase::open_shared(storage, &name)
                        .map_err(error)?
                        .retire_and_remove()
                        .await?;
                }
            }
            let mut open = self
                .open
                .lock()
                .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
            self.evict(scope, id, &mut open)?;
            drop(open);
            self.local_copies.set_sql_initializing(scope, id, true)?;
            return self.local_copies.complete(scope, id);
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
            Database::open_existing(&path)
                .map_err(|error| io::Error::other(error.to_string()))?
                .retire_and_remove()
                .await?;
        }
        let mut kv_path = path;
        kv_path.set_extension("kv.redb");
        let kv = self
            .kv_open
            .lock()
            .map_err(|_error| io::Error::other("database KV runtime lock poisoned"))?
            .get(&key)
            .cloned();
        if let Some(kv) = kv {
            kv.retire_and_remove().await?;
        } else if retirement_marker(&kv_path).exists() {
            KvDatabase::remove_retired(&kv_path)?;
        } else if kv_path.exists() {
            KvDatabase::open_with_table(&kv_path, "kv")
                .map_err(|error| io::Error::other(error.to_string()))?
                .retire_and_remove()
                .await?;
        }
        {
            let mut open = self
                .open
                .lock()
                .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
            self.evict(scope, id, &mut open)?;
        };
        self.local_copies.set_sql_initializing(scope, id, true)?;
        self.local_copies.complete(scope, id)
    }

    /// Permits new local copies for an owner.
    ///
    /// # Errors
    ///
    /// Returns an error if the local copy policy cannot be updated.
    pub fn activate_owner(&self, owner: &str) -> io::Result<()> {
        self.local_copies.set_owner_retired(owner, false)
    }

    /// Retires and removes all managed local database copies for an owner.
    ///
    /// # Errors
    ///
    /// Returns an error if owner retirement or any copy removal fails.
    pub async fn remove_owner_copies(&self, owner: &str) -> io::Result<()> {
        let resources = {
            let _open = self
                .open
                .lock()
                .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
            let _kv = self
                .kv_open
                .lock()
                .map_err(|_error| io::Error::other("database KV runtime lock poisoned"))?;
            self.local_copies.set_owner_retired(owner, true)?;
            self.catalog.owner_resources(owner)?
        };
        let mut result = Ok(());
        for (app, id) in resources {
            let removal = self
                .remove_local_copy(&CopyScope(owner.to_owned(), app), id)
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

    fn copy_path(&self, scope: &impl StorageNamespace, id: DatabaseId) -> io::Result<PathBuf> {
        let path = database_path(&self.root, scope, id)?;
        let generation = self.local_copies.generation(scope, id)?;
        if generation == 0 {
            return Ok(path);
        }
        Ok(path
            .parent()
            .expect("database path has namespace parent")
            .join(format!("{id}.copies"))
            .join(generation.to_string())
            .join(format!("{id}.redb")))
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
        if self.shared.is_none() && self.local_copies.sql_initializing(scope, id)? {
            initialize_database(&path)?;
        }
        let database = Arc::new(if self.shared.is_some() {
            self.shared_sql(scope, id)?
        } else {
            Database::open_existing(path)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?
        });
        self.local_copies.set_sql_initializing(scope, id, false)?;
        open.insert(key, Arc::clone(&database));
        drop(open);
        self.changes.send_replace(());
        Ok(Some(database))
    }

    /// Opens a selected KV database copy.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace, selection, local copy, or database is invalid or unavailable.
    ///
    /// # Panics
    ///
    /// Panics if an internal database copy path has no parent.
    pub fn open_kv_selected<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<Arc<KvDatabase>>> {
        self.require_local_copy(scope, id)?;
        let _sql_open = self
            .open
            .lock()
            .map_err(|_error| io::Error::other("database runtime lock poisoned"))?;
        let mut open = self
            .kv_open
            .lock()
            .map_err(|_error| io::Error::other("database KV runtime lock poisoned"))?;
        self.require_local_copy(scope, id)?;
        if !self.register_selected(scope, id)? {
            return Ok(None);
        }
        self.catalog.confirm_kv(scope, id)?;
        let key = database_key(scope, id);
        if let Some(store) = open.get(&key) {
            let store = Arc::clone(store);
            drop(open);
            return Ok(Some(store));
        }
        if let Some(storage) = &self.shared {
            let store = Arc::new(
                KvDatabase::open_shared(storage, &self.resource_namespace(scope, id)?)
                    .map_err(error)?,
            );
            open.insert(key, Arc::clone(&store));
            drop(open);
            self.changes.send_replace(());
            return Ok(Some(store));
        }
        let mut path = self.copy_path(scope, id)?;
        fs::create_dir_all(path.parent().expect("copy path has parent"))?;
        path.set_extension("kv.redb");
        let store = Arc::new(
            KvDatabase::open_with_table(path, "kv")
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?,
        );
        open.insert(key, Arc::clone(&store));
        drop(open);
        self.changes.send_replace(());
        Ok(Some(store))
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
        fs::create_dir_all(path.parent().expect("copy path has parent"))?;
        let database = Arc::new(if self.shared.is_some() {
            self.shared_sql(scope, id)?
        } else {
            Database::open_existing(path)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?
        });
        self.local_copies.set_sql_initializing(scope, id, false)?;
        open.insert(key, Arc::clone(&database));
        drop(open);
        self.changes.send_replace(());
        Ok(Some(database))
    }
}

fn initialize_database(path: &Path) -> io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    let parent = path.parent().expect("database path has parent");
    fs::create_dir_all(parent)?;
    let staging = path.with_extension("initializing.redb");
    remove_initializing_file(&staging)?;
    drop(
        Database::open(&staging)
            .map_err(|_error| io::Error::other("database initialization failed"))?,
    );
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

fn database_key(scope: &impl StorageNamespace, id: DatabaseId) -> (String, Id, DatabaseId) {
    (scope.user_sub().to_owned(), scope.application_id(), id)
}

fn database_path(
    root: &Path,
    scope: &impl StorageNamespace,
    id: DatabaseId,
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
    Ok(root
        .join("databases")
        .join(scope.user_sub())
        .join(scope.application_id().to_string())
        .join(format!("{id}.redb")))
}

#[cfg(test)]
mod tests {
    use std::{env, fs, io, path::Path, process, slice, time::Duration};

    use db::{adapters::EmbeddedDatabase, ofdb::up};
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
        scope: &Scope,
        resource: &DatabaseResource,
    ) {
        let database = EmbeddedDatabase::open(root)
            .await
            .expect("restart retired host");
        let runtime = DatabaseRuntime::with_shared(database.storage(), database.client())
            .expect("retired runtime");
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
        let fresh_kv = runtime
            .open_kv_selected(scope, resource.id)
            .expect("fresh KV")
            .expect("same resource identity");
        assert!(
            fresh_kv
                .client()
                .get("saved")
                .await
                .expect("fresh generation")
                .is_none()
        );
        drop(fresh_kv);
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
        up(&left.client()).await.expect("left schema");
        let left_catalog = DatabaseCatalog::with_client(left.client());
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
        up(&right.client()).await.expect("right schema");
        let right_catalog = DatabaseCatalog::with_client(right.client());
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
        up(&source.client()).await.expect("source schema");
        let source_catalog = DatabaseCatalog::with_client(source.client());
        source_catalog
            .apply_tombstone(&scope, id)
            .expect("learn deletion without registration");
        receiver
            .import_history(source.export_history().await.expect("deletion history"))
            .await
            .expect("receive deletion before registration");
        let receiver_catalog = DatabaseCatalog::with_client(receiver.client());
        assert!(
            !receiver_catalog
                .register_selected(&scope, id)
                .expect("deny local registration")
        );

        up(&late.client()).await.expect("late schema");
        let late_catalog = DatabaseCatalog::with_client(late.client());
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
    fn standalone_pull_requires_a_warm_owner_and_does_not_touch_the_cold_file() {
        let root = env::temp_dir().join(format!("pull-standalone-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let runtime = DatabaseRuntime::new(root.clone()).expect("runtime");
        let resource = runtime
            .ensure(&scope, "first-upload", None)
            .expect("provision through authorized path");
        let path = runtime
            .copy_path(&scope, resource.id)
            .expect("physical copy path");
        drop(runtime);
        let before = fs::read(&path).expect("cold file");

        let runtime = DatabaseRuntime::new(root.clone()).expect("reopen catalog");
        assert!(
            runtime
                .open_existing_for_pull(&scope, resource.id)
                .expect("cold Pull lookup")
                .is_none()
        );
        assert_eq!(fs::read(&path).expect("file unchanged"), before);
        let ordinary = runtime
            .open_existing(&scope, resource.id)
            .expect("ordinary open")
            .expect("live copy");
        let pull = runtime
            .open_existing_for_pull(&scope, resource.id)
            .expect("warm Pull")
            .expect("open copy");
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
        for runtime in [
            DatabaseRuntime::new(root.join("standalone")).expect("standalone runtime"),
            DatabaseRuntime::with_shared(database.storage(), database.client())
                .expect("shared runtime"),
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
        let runtime = DatabaseRuntime::new(root.clone()).expect("runtime");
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
        let runtime =
            DatabaseRuntime::with_shared(database.storage(), database.client()).expect("runtime");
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
        let peer_catalog = DatabaseCatalog::with_client(peer.client());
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
        let runtime = DatabaseRuntime::with_shared(database.storage(), database.client())
            .expect("restart runtime");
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
    }

    #[tokio::test]
    async fn shared_resources_restart_and_retire_without_sidecars_or_host_loss() {
        let root = env::temp_dir().join(format!("shared-resource-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let database = EmbeddedDatabase::open(&root).await.expect("host database");
        let runtime =
            DatabaseRuntime::with_shared(database.storage(), database.client()).expect("runtime");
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
        let runtime = DatabaseRuntime::with_shared(database.storage(), database.client())
            .expect("restart runtime");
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
        kv.client().get("saved").await.unwrap_err();
        database
            .client()
            .execute_sql("SELECT * FROM users", None)
            .await
            .expect("control plane survives retirement");
        assert!(root.join("unified.redb").is_file());
        assert_eq!(fs::read_dir(&root).expect("single file layout").count(), 1);
        drop(kv);
        drop(sql);
        drop(runtime);
        drop(database);
        assert_retired_copy_reselection(&root, &scope, &resource).await;
        fs::remove_dir_all(root).expect("cleanup");
    }

    #[tokio::test]
    async fn selected_sql_initialization_survives_kv_first_admission_and_restart() {
        let root = env::temp_dir().join(format!("selected-initialization-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let id = Id::now_v7();
        let runtime = DatabaseRuntime::new(root.clone()).expect("runtime");
        drop(
            runtime
                .open_kv_selected(&scope, id)
                .expect("KV-first fresh admission")
                .expect("KV"),
        );
        drop(runtime);
        let runtime =
            DatabaseRuntime::new(root.clone()).expect("restart before SQL initialization");
        let owner = runtime
            .open_selected(&scope, id)
            .expect("durable fresh SQL intent")
            .expect("SQL");
        owner.client().execute_sql("CREATE TABLE records (id TEXT PRIMARY KEY); INSERT INTO records (id) VALUES ('persisted')", None).await.expect("commit selected SQL data");
        drop(owner);
        drop(runtime);
        let runtime =
            DatabaseRuntime::new(root.clone()).expect("restart acknowledged selected copy");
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
            let source = DatabaseRuntime::new(root.join("source")).expect("source Node");
            let resource = source
                .ensure(&scope, "selected", None)
                .expect("remote logical resource");
            let target = root.join("target");
            let runtime = DatabaseRuntime::new(target.clone()).expect("target Node");
            drop(
                runtime
                    .open_kv_selected(&scope, resource.id)
                    .expect("admit fresh selected resource")
                    .expect("KV"),
            );
            let path =
                super::database_path(&target, &scope, resource.id).expect("selected copy path");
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
            let runtime = DatabaseRuntime::new(target).expect("restart acknowledged copy");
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
            let runtime = DatabaseRuntime::new(root.clone()).expect("runtime");
            let (resource, initializing) = runtime
                .catalog
                .reserve(&scope, "interrupted", None)
                .expect("durable creation intent");
            assert!(initializing);
            let path = super::database_path(&root, &scope, resource.id).expect("content path");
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
            let runtime = DatabaseRuntime::new(root.clone()).expect("restart interrupted intent");
            runtime
                .remove_owner_copies("owner")
                .await
                .expect("retire initializing intent");
            assert!(!path.exists());
            assert!(!stage.exists());
            runtime.ensure(&scope, "interrupted", None).unwrap_err();
            drop(runtime);
            let runtime = DatabaseRuntime::new(root.clone()).expect("restart retired intent");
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
    async fn local_copy_retirement_removes_both_phases_and_reselection_uses_fresh_generation() {
        let root = env::temp_dir().join(format!("database-retirement-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let runtime = DatabaseRuntime::new(root.clone()).expect("runtime");
        let (retired, handle) = runtime.create(&scope, None).expect("managed local copy");
        let (unrelated, other_handle) = runtime.create(&scope, None).expect("unrelated copy");
        let kv = runtime
            .open_kv_selected(&scope, retired.id)
            .expect("KV copy")
            .expect("KV owner");
        kv.client()
            .set("old", KvValue::Integer(1), None)
            .await
            .expect("KV source");
        runtime
            .reconcile_selected_copies(&[(scope.subject.to_owned(), scope.application, retired.id)])
            .await
            .expect("observe trusted selection without a peer");
        runtime
            .reconcile_selected_copies(&[])
            .await
            .expect("learned deselection retires managed copy");
        runtime
            .remove_local_copy(&scope, retired.id)
            .await
            .expect("public owners complete both phases");
        assert!(
            handle
                .client()
                .translate_and_execute("CREATE TABLE denied (id UUID PRIMARY KEY)", &SqlTranslator)
                .await
                .is_err(),
            "old owner handle is revoked"
        );
        assert!(
            kv.client().get("old").await.is_err(),
            "issued KV client revoked"
        );
        let old_path = super::database_path(&root, &scope, retired.id).expect("old path");
        assert!(!old_path.exists());
        assert!(!old_path.with_extension("kv.redb").exists());
        runtime.open(&scope, retired.id).unwrap_err();
        runtime.open_selected(&scope, retired.id).unwrap_err();
        runtime.open_kv_selected(&scope, retired.id).unwrap_err();
        assert!(
            runtime
                .open(&scope, unrelated.id)
                .expect("unrelated survives")
                .is_some()
        );
        assert!(
            !runtime
                .is_tombstoned(&scope, retired.id)
                .expect("not global deletion")
        );
        drop(handle);
        drop(other_handle);
        drop(runtime);
        let reopened = DatabaseRuntime::new(root.clone()).expect("offline restart");
        reopened.open(&scope, retired.id).unwrap_err();
        reopened
            .remove_local_copy(&scope, retired.id)
            .await
            .expect("completed retry is idempotent");
        reopened
            .reconcile_selected_copies(&[(scope.subject.to_owned(), scope.application, retired.id)])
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
        drop(fresh);
        assert!(
            reopened
                .open(&scope, unrelated.id)
                .expect("unrelated restart")
                .is_some()
        );
        drop(reopened);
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
        let runtime = DatabaseRuntime::new(root.clone()).expect("runtime");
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
        let restarted = DatabaseRuntime::new(root.clone()).expect("offline restart");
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
    async fn sql_phase_survives_kv_owner_failure_and_restart_retry() {
        let root = env::temp_dir().join(format!("phase-retry-{}", Id::now_v7()));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let runtime = DatabaseRuntime::new(root.clone()).expect("runtime");
        let (resource, sql) = runtime.create(&scope, None).expect("SQL copy");
        let sql_path =
            super::database_path(&root, &scope, resource.id).expect("dedicated SQL path");
        let kv_path = sql_path.with_extension("kv.redb");
        let foreign_kv = ofdb_kv::Database::open_with_table(&kv_path, "kv")
            .expect("separately issued native owner");
        runtime
            .reconcile_selected_copies(&[("owner".into(), scope.application, resource.id)])
            .await
            .expect("observe");
        runtime
            .reconcile_selected_copies(&[])
            .await
            .expect_err("KV live native owner prevents completion");
        assert!(
            !sql_path.exists(),
            "successful SQL phase is not rolled back"
        );
        assert!(kv_path.exists(), "failed KV phase is not falsely removed");
        runtime.open(&scope, resource.id).unwrap_err();
        sql.client()
            .translate_and_execute("CREATE TABLE denied (id UUID PRIMARY KEY)", &SqlTranslator)
            .await
            .unwrap_err();
        runtime
            .reconcile_selected_copies(&[("owner".into(), scope.application, resource.id)])
            .await
            .expect_err("reselection while KV cleanup is pending");
        runtime
            .reconcile_selected_copies(&[])
            .await
            .expect_err("newer deselection wins pending reselection");
        drop(sql);
        drop(runtime);
        drop(foreign_kv);
        let reopened = DatabaseRuntime::new(root.clone()).expect("restart with pending intent");
        reopened.open(&scope, resource.id).unwrap_err();
        reopened
            .reconcile_selected_copies(&[])
            .await
            .expect("owner-only retry completes remaining phase");
        assert!(!kv_path.exists());
        assert!(
            reopened.open(&scope, resource.id).is_err(),
            "pending reselection cancelled by newer deselection cannot reactivate"
        );
        reopened
            .reconcile_selected_copies(&[("owner".into(), scope.application, resource.id)])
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
        let runtime = DatabaseRuntime::new(root.clone()).expect("runtime opens");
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

    #[allow(
        clippy::significant_drop_tightening,
        reason = "KV commit and rollback consume and drop their transactions"
    )]
    #[tokio::test]
    async fn kv_sidecar_persists_across_runtime_reopen_and_deleted_resources_stay_tombstoned() {
        let root = env::temp_dir().join(format!(
            "database-runtime-kv-{}-{}",
            process::id(),
            Id::now_v7()
        ));
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let runtime = DatabaseRuntime::new(root.clone()).expect("runtime opens");
        let (resource, _database) = runtime
            .create(&scope, Some("with-kv".into()))
            .expect("database creates");
        let kv_store = runtime
            .open_kv_selected(&scope, resource.id)
            .expect("KV sidecar opens")
            .expect("created resource remains available");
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

        let runtime = DatabaseRuntime::new(root.clone()).expect("runtime reopens");
        let kv_store = runtime
            .open_kv_selected(&scope, resource.id)
            .expect("persisted KV sidecar opens")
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
                .delete(&scope, resource.id)
                .expect("resource tombstones")
        );
        drop(kv_store);
        drop(runtime);

        let runtime = DatabaseRuntime::new(root.clone()).expect("runtime reopens after deletion");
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
        let runtime = DatabaseRuntime::new(root.clone()).expect("runtime opens");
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

        let runtime = DatabaseRuntime::new(root.clone()).expect("runtime reopens");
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
}
