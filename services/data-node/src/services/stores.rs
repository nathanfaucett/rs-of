use std::{fs, io, path::Path, sync::Arc};

use db::{Service, Store};
use ofdb_kv::Database as KvDatabase;
use ofdb_sql::Database as SqlDatabase;

use super::resources::ResourceStore;

/// The stores that a Node opens for services. Each store belongs to one service.
#[derive(Clone)]
pub struct NodeStores {
    pub(super) identity: SqlDatabase,
    pub(super) signing_keys: Arc<KvDatabase>,
    pub(super) policy: SqlDatabase,
    pub(super) devices: SqlDatabase,
    pub(super) resources: Arc<ResourceStore>,
}

impl NodeStores {
    /// Opens the service stores of a standalone Node.
    ///
    /// # Errors
    /// Returns an error if a store cannot be opened.
    pub fn open(root: &Path, resources: Arc<ResourceStore>) -> io::Result<Self> {
        let directory = root.join("services");
        fs::create_dir_all(&directory)?;
        let sql = |store: Store| {
            SqlDatabase::open(directory.join(store.name()).with_extension("redb"))
                .map_err(io::Error::other)
        };
        Ok(Self {
            identity: sql(Store::Identity)?,
            signing_keys: KvDatabase::open(directory.join("signing-keys.redb"))
                .map(Arc::new)
                .map_err(io::Error::other)?,
            policy: sql(Store::Policy)?,
            devices: sql(Store::Devices)?,
            resources,
        })
    }
}

/// The only access rule for a store. The listener and in-process callers both use it.
pub(super) fn check(service: Service, store: Store) -> io::Result<()> {
    if store.service() == service {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{service:?} cannot open the {} store", store.name()),
    ))
}
