use std::{collections::BTreeMap, fmt, fs, io, path::PathBuf, sync::Mutex};

#[path = "sql_catalog.rs"]
mod sql_catalog;

use of_model::{
    id::Id,
    storage::{
        namespace::StorageNamespace,
        resource_catalog::{ResourceCatalog, ResourceIdentity, ResourceKind},
    },
};
use ofdb_sql::{Client, Database};

const SCHEMA_SQL: &str = include_str!("database_catalog_schema.sql");

use crate::{
    ResourceGrants, ResourceOwner,
    persistence::{error, run},
};
use db::ofdb::initialize;

pub use of_model::storage::database_resource::{DatabaseId, DatabaseResource};

#[derive(Clone, Debug)]
struct CatalogRecord {
    resource: DatabaseResource,
    deleted: bool,
    initializing: bool,
}

#[derive(Default)]
struct Catalog {
    records: BTreeMap<DatabaseId, CatalogRecord>,
}

#[derive(Clone, Copy)]
enum CatalogTable {
    Sql,
    Kv,
}

impl CatalogTable {
    const fn name(self) -> &'static str {
        match self {
            Self::Sql => "databases",
            Self::Kv => "kv_databases",
        }
    }
}

pub struct DatabaseCatalog {
    client: Client,
    table: CatalogTable,
    lock: Mutex<()>,
}

impl fmt::Debug for DatabaseCatalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatabaseCatalog").finish_non_exhaustive()
    }
}

impl DatabaseCatalog {
    /// Opens the standalone catalog.
    ///
    /// # Errors
    ///
    /// Returns an error if the catalog cannot be opened or initialized.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "the public constructor accepts an owned catalog root"
    )]
    pub fn new(root: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        let catalog = root.join("catalog.redb");
        if !catalog.try_exists()? && fs::read_dir(&root)?.next().transpose()?.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "database catalog is missing from a nonempty data directory",
            ));
        }
        let client = Database::open(catalog).map_err(error)?.client();
        Self::with_client(client)
    }

    /// Initializes or validates the Storage catalog on a shared SQL client.
    ///
    /// # Errors
    /// Returns an error if the retained catalog schema is incompatible.
    pub fn with_client(client: Client) -> io::Result<Self> {
        run(async { initialize(&client, SCHEMA_SQL).await.map_err(error) })?;
        Ok(Self {
            client,
            table: CatalogTable::Sql,
            lock: Mutex::new(()),
        })
    }

    /// Uses the independent KV catalog in the same Storage host.
    #[must_use]
    pub fn kv(&self) -> Self {
        Self {
            client: self.client.clone(),
            table: CatalogTable::Kv,
            lock: Mutex::new(()),
        }
    }

    /// Returns the grant store on the same Storage catalog.
    #[must_use]
    pub fn grants(&self) -> ResourceGrants {
        ResourceGrants::new(self.client.clone())
    }

    /// Enumerates replica identities, including deletions that must still propagate.
    ///
    /// # Errors
    /// Returns an error for unreadable or malformed catalog records.
    pub async fn identities(&self) -> io::Result<Vec<(ResourceOwner, DatabaseId)>> {
        let rows = self
            .client
            .execute_sql(
                &format!(
                    "SELECT owner_subject, application_id, resource_id FROM {}",
                    self.table.name()
                ),
                None,
            )
            .await
            .map_err(error)?;
        rows[0]
            .rows
            .iter()
            .map(|row| {
                use ofdb_sql::decode;
                Ok((
                    ResourceOwner {
                        user_sub: decode(&row.values[0], "owner_subject").map_err(error)?,
                        application_id: decode(&row.values[1], "application_id").map_err(error)?,
                    },
                    decode(&row.values[2], "resource_id").map_err(error)?,
                ))
            })
            .collect()
    }

    /// Finds the owner of a SQL or KV identity, including tombstones.
    /// Unknown or conflicting identities return `None`. Filesystem identities
    /// are indexed by `ScopedFileSystemRuntime`.
    ///
    /// # Errors
    /// Returns an error if the index cannot be read.
    pub fn owner_scope(
        &self,
        kind: ResourceKind,
        id: DatabaseId,
    ) -> io::Result<Option<ResourceOwner>> {
        let table = match kind {
            ResourceKind::Sql => CatalogTable::Sql,
            ResourceKind::Kv => CatalogTable::Kv,
            ResourceKind::FileSystem => return Ok(None),
        };
        sql_catalog::owner_scope(&self.client, table.name(), id)
    }

    fn with_catalog<R: Send>(
        &self,
        scope: &impl StorageNamespace,
        write: bool,
        edit: impl FnOnce(&mut Catalog) -> io::Result<R> + Send,
    ) -> io::Result<R> {
        validate_subject(scope.user_sub())?;
        if scope.application_id().is_nil() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid storage namespace",
            ));
        }
        let _guard = self
            .lock
            .lock()
            .map_err(|_error| io::Error::other("database catalog lock poisoned"))?;
        sql_catalog::edit(
            &self.client,
            self.table.name(),
            scope.user_sub(),
            scope.application_id(),
            write,
            edit,
        )
    }

    /// Creates a database Resource in `scope`.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog cannot be updated.
    pub fn create<S: StorageNamespace>(
        &self,
        scope: &S,
        name: Option<String>,
    ) -> io::Result<DatabaseResource> {
        self.with_catalog(scope, true, |catalog| {
            let resource = DatabaseResource {
                id: DatabaseId::now_v7(),
                name,
            };
            catalog.records.insert(
                resource.id,
                CatalogRecord {
                    resource: resource.clone(),
                    deleted: false,
                    initializing: false,
                },
            );
            Ok(resource)
        })
    }

    pub(crate) fn reserve<S: StorageNamespace>(
        &self,
        scope: &S,
        key: &str,
        name: Option<String>,
    ) -> io::Result<(DatabaseResource, bool)> {
        let id = match self.table {
            CatalogTable::Sql => creation_id(scope, key)?,
            CatalogTable::Kv => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "creation keys are SQL only",
                ));
            }
        };
        self.with_catalog(scope, true, |catalog| {
            if let Some(record) = catalog.records.get(&id) {
                if record.deleted {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "database deleted",
                    ));
                }
                return Ok((record.resource.clone(), record.initializing));
            }
            let resource = DatabaseResource { id, name };
            catalog.records.insert(
                id,
                CatalogRecord {
                    resource: resource.clone(),
                    deleted: false,
                    initializing: true,
                },
            );
            Ok((resource, true))
        })
    }

    pub(crate) fn finish_creation<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<()> {
        self.with_catalog(scope, true, |catalog| {
            let record = catalog
                .records
                .get_mut(&id)
                .filter(|r| !r.deleted)
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "database not found"))?;
            record.initializing = false;
            Ok(())
        })
    }

    /// Lists live database Resources in `scope`.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog cannot be read.
    pub fn list<S: StorageNamespace>(&self, scope: &S) -> io::Result<Vec<DatabaseResource>> {
        self.with_catalog(scope, false, |catalog| {
            Ok(catalog
                .records
                .values()
                .filter(|&record| !record.deleted && !record.initializing)
                .cloned()
                .map(|record| record.resource)
                .collect())
        })
    }

    /// Registers a selected database Resource without reviving a Tombstone.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog cannot be updated.
    pub fn register_selected<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<bool> {
        self.with_catalog(scope, true, |catalog| {
            if let Some(record) = catalog.records.get(&id) {
                return Ok(!record.deleted && !record.initializing);
            }
            let resource = DatabaseResource { id, name: None };
            catalog.records.insert(
                id,
                CatalogRecord {
                    resource,
                    deleted: false,
                    initializing: false,
                },
            );
            Ok(true)
        })
    }

    /// Forgets a live Resource whose local copy is gone. This records no Tombstone.
    pub(crate) fn forget<S: StorageNamespace>(&self, scope: &S, id: DatabaseId) -> io::Result<()> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_error| io::Error::other("database catalog lock poisoned"))?;
        sql_catalog::forget(
            &self.client,
            self.table.name(),
            scope.user_sub(),
            scope.application_id(),
            id,
        )
    }

    pub(crate) fn lifecycle<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<Option<bool>> {
        self.with_catalog(scope, false, |catalog| {
            Ok(catalog.records.get(&id).map(|record| record.initializing))
        })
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
        self.with_catalog(scope, false, |catalog| {
            Ok(catalog
                .records
                .get(&id)
                .filter(|record| !record.deleted && !record.initializing)
                .map(|record| record.resource.clone()))
        })
    }

    /// Finds a live keyed Resource in the exact namespace, without reserving it.
    /// # Errors
    /// Returns an error for an initializing Resource, invalid key, namespace, or read failure.
    pub fn get_by_creation_key<S: StorageNamespace>(
        &self,
        scope: &S,
        key: &str,
    ) -> io::Result<Option<DatabaseResource>> {
        let id = match self.table {
            CatalogTable::Sql => creation_id(scope, key)?,
            CatalogTable::Kv => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "creation keys are SQL only",
                ));
            }
        };
        self.with_catalog(scope, false, |catalog| match catalog.records.get(&id) {
            Some(record) if !record.deleted && record.initializing => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "database is initializing",
            )),
            Some(record) if !record.deleted => Ok(Some(record.resource.clone())),
            _ => Ok(None),
        })
    }

    /// Marks a database Resource as deleted.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog cannot be updated.
    pub fn delete<S: StorageNamespace>(&self, scope: &S, id: DatabaseId) -> io::Result<bool> {
        self.with_catalog(scope, true, |catalog| {
            let Some(record) = catalog
                .records
                .get_mut(&id)
                .filter(|record| !record.deleted && !record.initializing)
            else {
                return Ok(false);
            };
            record.deleted = true;
            Ok(true)
        })
    }

    /// Applies an absorbing deletion Tombstone.
    ///
    /// # Errors
    ///
    /// Returns an error if the namespace is invalid or the catalog cannot be updated.
    pub fn apply_tombstone<S: StorageNamespace>(
        &self,
        scope: &S,
        id: DatabaseId,
    ) -> io::Result<()> {
        self.with_catalog(scope, true, |catalog| {
            if catalog
                .records
                .get(&id)
                .is_some_and(|record| record.deleted)
            {
                return Ok(());
            }
            let record = catalog.records.entry(id).or_insert_with(|| CatalogRecord {
                resource: DatabaseResource { id, name: None },
                deleted: true,
                initializing: false,
            });
            record.deleted = true;
            Ok(())
        })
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
        self.with_catalog(scope, false, |catalog| {
            Ok(catalog
                .records
                .get(&id)
                .is_some_and(|record| record.deleted))
        })
    }
}

impl ResourceCatalog for DatabaseCatalog {
    #[allow(
        clippy::future_not_send,
        reason = "ResourceCatalog does not require Send futures"
    )]
    #[allow(
        clippy::unused_async_trait_impl,
        reason = "ResourceCatalog defines an asynchronous lookup contract"
    )]
    async fn contains(
        &self,
        namespace: &dyn StorageNamespace,
        resource: &ResourceIdentity,
    ) -> Result<bool, String> {
        let kind = match self.table {
            CatalogTable::Sql => ResourceKind::Sql,
            CatalogTable::Kv => ResourceKind::Kv,
        };
        if resource.kind != kind {
            return Ok(false);
        }
        let Ok(id) = resource.id.parse::<DatabaseId>() else {
            return Ok(false);
        };
        self.get(&NamespaceRef(namespace), id)
            .map(|entry| entry.is_some())
            .map_err(|error| error.to_string())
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

fn validate_subject(subject: &str) -> io::Result<()> {
    if subject.is_empty()
        || matches!(subject, "." | "..")
        || !subject
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid storage namespace",
        ));
    }
    Ok(())
}

fn creation_id(scope: &impl StorageNamespace, key: &str) -> io::Result<DatabaseId> {
    if key.is_empty() || key.len() > 128 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid creation key",
        ));
    }
    let identity = serde_json::to_vec(&[
        "of:database:creation:v1",
        scope.user_sub(),
        &scope.application_id().to_string(),
        key,
    ])?;
    Ok(DatabaseId::new_v5(&DatabaseId::NAMESPACE_URL, &identity))
}

#[cfg(test)]
mod tests {
    use std::{env, fs, io::ErrorKind, process};

    use of_model::{
        id::Id,
        storage::{
            database_resource::DatabaseResource,
            namespace::StorageNamespace,
            resource_catalog::{ResourceCatalog, ResourceIdentity, ResourceKind},
        },
    };

    use crate::database_catalog::DatabaseCatalog;

    #[derive(Clone, Copy)]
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

    #[tokio::test]
    #[allow(
        clippy::too_many_lines,
        reason = "One grant lifecycle establishes every invite state transition"
    )]
    async fn grants_move_through_the_invite_states_then_revoke() {
        use crate::{GrantState, MemberRole, ResourceGrant};

        let root = env::temp_dir().join(format!("resource-grants-{}", Id::now_v7()));
        let application = Id::now_v7();
        let id = Id::now_v7();
        let mut grant = ResourceGrant {
            member_subject: "member".into(),
            role: MemberRole::ReadOnly,
            public_key: Vec::new(),
            wrapped_key: Vec::new(),
            state: GrantState::Pending,
        };
        let other = ResourceGrant {
            member_subject: "other-member".into(),
            ..grant.clone()
        };
        let catalog = DatabaseCatalog::new(root.clone()).expect("catalog opens");
        let grants = catalog.grants();
        grants
            .put(application, ResourceKind::Sql, id, &grant)
            .expect("store grant");
        grants
            .put(application, ResourceKind::Sql, id, &other)
            .expect("store other member");
        assert!(
            !grants
                .wrap(application, ResourceKind::Sql, id, "member", vec![8])
                .expect("wrap pending grant"),
            "a pending grant carries no public key to wrap to"
        );
        assert!(
            !grants
                .claim(application, ResourceKind::Sql, id, "member")
                .expect("claim pending grant"),
            "a pending grant is not ready to claim"
        );
        assert_eq!(
            grants
                .submit_public_key(application, ResourceKind::Sql, id, "member", Vec::new())
                .expect_err("reject empty public key")
                .kind(),
            ErrorKind::InvalidInput
        );
        assert!(
            grants
                .submit_public_key(application, ResourceKind::Sql, id, "member", vec![7])
                .expect("submit public key"),
            "the member binds its public key to its own grant"
        );
        assert_eq!(
            grants
                .wrap(application, ResourceKind::Sql, id, "member", Vec::new())
                .expect_err("reject empty wrapped key")
                .kind(),
            ErrorKind::InvalidInput
        );
        assert!(
            grants
                .wrap(application, ResourceKind::Sql, id, "member", vec![8])
                .expect("wrap vault key"),
            "the owner stores the wrapped vault key on the keyed grant"
        );
        assert!(
            !grants
                .submit_public_key(application, ResourceKind::Sql, id, "member", vec![7])
                .expect("submit on ready grant"),
            "a ready grant keeps its key material"
        );
        assert!(
            grants
                .claim(application, ResourceKind::Sql, id, "member")
                .expect("claim ready grant"),
            "the member accepts the ready grant"
        );
        assert!(
            !grants
                .claim(application, ResourceKind::Sql, id, "member")
                .expect("claim twice"),
            "a claimed grant cannot claim again"
        );
        grant.public_key = vec![7];
        grant.wrapped_key = vec![8];
        grant.state = GrantState::Claimed;
        drop(grants);
        drop(catalog);
        let catalog = DatabaseCatalog::new(root.clone()).expect("catalog reopens");
        let grants = catalog.grants();
        assert_eq!(
            grants
                .get(application, ResourceKind::Sql, id, "member")
                .expect("load"),
            Some(grant)
        );
        assert_eq!(
            grants
                .get(application, ResourceKind::Kv, id, "member")
                .expect("other kind"),
            None
        );
        grants
            .remove(application, ResourceKind::Sql, id, "member")
            .expect("revoke");
        assert_eq!(
            grants
                .get(application, ResourceKind::Sql, id, "member")
                .expect("load after revoke"),
            None
        );
        assert_eq!(
            grants
                .get(application, ResourceKind::Sql, id, "other-member")
                .expect("other grant"),
            Some(other)
        );
        drop(grants);
        drop(catalog);
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[tokio::test]
    async fn resolves_owner_by_kind_after_independent_registrations_reconcile() {
        let scope = Scope {
            subject: "owner",
            application: Id::now_v7(),
        };
        let stored = ofdb_sql::Database::in_memory();
        let catalog = DatabaseCatalog::with_client(stored.client()).expect("catalog opens");
        let id = Id::now_v7();
        assert!(
            catalog
                .owner_scope(ResourceKind::Sql, id)
                .expect("lookup")
                .is_none()
        );
        assert!(catalog.register_selected(&scope, id).expect("register"));
        let independent = ofdb_sql::Database::in_memory();
        let second = DatabaseCatalog::with_client(independent.client()).expect("second catalog");
        assert!(
            second
                .register_selected(&scope, id)
                .expect("register independently")
        );
        catalog.apply_tombstone(&scope, id).expect("tombstone");
        stored
            .import_history(
                independent
                    .export_history()
                    .await
                    .expect("independent history"),
            )
            .await
            .expect("reconcile catalog rows");
        drop(stored);
        assert!(
            !catalog
                .register_selected(&scope, id)
                .expect("register after deletion")
        );
        let owner = catalog
            .owner_scope(ResourceKind::Sql, id)
            .expect("lookup")
            .expect("owner");
        assert_eq!(owner.user_sub(), scope.subject);
        assert_eq!(owner.application_id(), scope.application);
        assert!(
            catalog
                .owner_scope(ResourceKind::Kv, id)
                .expect("lookup")
                .is_none()
        );
    }

    #[test]
    fn refuses_to_initialize_over_existing_data_without_a_catalog() {
        let root = env::temp_dir().join(format!("database-catalog-existing-{}", Id::now_v7()));
        fs::create_dir_all(&root).expect("existing data directory");
        fs::write(root.join("existing-data"), b"data").expect("existing data");
        DatabaseCatalog::new(root.clone()).expect_err("existing data requires a catalog");
        assert!(!root.join("catalog.redb").exists());
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[tokio::test]
    async fn standalone_catalog_does_not_create_other_owners_tables() {
        let root = env::temp_dir().join(format!("database-catalog-schema-{}", Id::now_v7()));
        let catalog = DatabaseCatalog::new(root.clone()).expect("catalog root is created");
        for table in ["users", "devices"] {
            catalog
                .client
                .execute_sql(&format!("SELECT * FROM {table} LIMIT 0"), None)
                .await
                .expect_err("standalone catalog must not create other owners' tables");
        }
        drop(catalog);
        fs::remove_dir_all(root).expect("remove fixture");
    }

    #[tokio::test]
    async fn resources_are_isolated_persistent_and_tombstoned() {
        let root = env::temp_dir().join(format!(
            "database-catalog-{}-{}",
            process::id(),
            Id::now_v7()
        ));
        let scope = Scope {
            subject: "subject-a",
            application: Id::now_v7(),
        };
        let other_subject = Scope {
            subject: "subject-b",
            ..scope
        };
        let other_application = Scope {
            application: Id::now_v7(),
            ..scope
        };
        let catalog = DatabaseCatalog::new(root.clone()).expect("catalog root is created");

        let first = catalog
            .create(&scope, Some("same name".into()))
            .expect("first resource is created");
        let second = catalog
            .create(&scope, Some("same name".into()))
            .expect("second resource is created");
        assert_ne!(first.id, second.id);
        let first_identity = ResourceIdentity {
            kind: ResourceKind::Sql,
            id: first.id.to_string(),
        };
        assert!(
            catalog
                .contains(&scope, &first_identity)
                .await
                .expect("catalog lookup works")
        );
        assert!(
            !catalog
                .contains(&other_subject, &first_identity)
                .await
                .expect("foreign lookup works")
        );
        assert!(
            !catalog
                .contains(
                    &scope,
                    &ResourceIdentity {
                        kind: ResourceKind::FileSystem,
                        id: first.id.to_string(),
                    },
                )
                .await
                .expect("cross-kind lookup works")
        );
        assert_eq!(
            catalog.list(&other_subject).expect("other subject lists"),
            [] as [DatabaseResource; 0]
        );
        assert_eq!(
            catalog
                .list(&other_application)
                .expect("other application lists"),
            [] as [DatabaseResource; 0]
        );
        drop(catalog);

        let catalog = DatabaseCatalog::new(root.clone()).expect("catalog reopens");
        assert_eq!(
            catalog
                .list(&scope)
                .expect("resources list after restart")
                .len(),
            2
        );
        assert!(
            catalog
                .delete(&scope, first.id)
                .expect("resource tombstones")
        );
        assert!(
            catalog
                .get(&scope, first.id)
                .expect("lookup succeeds")
                .is_none()
        );
        assert!(
            !catalog
                .delete(&scope, first.id)
                .expect("repeat delete succeeds")
        );
        assert_eq!(
            catalog.list(&scope).expect("live list succeeds"),
            vec![second]
        );
        drop(catalog);
        fs::remove_dir_all(root).expect("test catalog is removed");
    }

    #[test]
    fn imported_tombstone_blocks_late_resource_provisioning_after_restart() {
        let root = env::temp_dir().join(format!(
            "database-catalog-imported-tombstone-{}-{}",
            process::id(),
            Id::now_v7()
        ));
        let scope = Scope {
            subject: "subject-a",
            application: Id::now_v7(),
        };
        let id = Id::now_v7();
        let catalog = DatabaseCatalog::new(root.clone()).expect("catalog root is created");
        catalog
            .apply_tombstone(&scope, id)
            .expect("unknown resource tombstone imports");
        assert!(
            !catalog
                .register_selected(&scope, id)
                .expect("late selected-resource projection is rejected")
        );
        drop(catalog);

        let catalog = DatabaseCatalog::new(root.clone()).expect("catalog reopens");
        assert!(
            catalog
                .is_tombstoned(&scope, id)
                .expect("imported tombstone survives restart")
        );
        assert!(
            !catalog
                .register_selected(&scope, id)
                .expect("reselection cannot revive imported tombstone")
        );
        drop(catalog);
        fs::remove_dir_all(root).expect("test catalog is removed");
    }

    #[test]
    fn rejects_invalid_namespace_paths() {
        let root = env::temp_dir().join(format!("database-catalog-invalid-{}", process::id()));
        let catalog = DatabaseCatalog::new(root.clone()).expect("catalog root is created");
        let scope = Scope {
            subject: "../other",
            application: Id::now_v7(),
        };
        catalog.list(&scope).unwrap_err();
        fs::remove_dir_all(root).expect("test catalog is removed");
    }
}
