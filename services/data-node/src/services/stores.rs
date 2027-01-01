#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{fs, io, path::Path, sync::Arc};

use db::{Service, Store, open_private_storage};
use ofdb_kv::Database as KvDatabase;
use ofdb_sql::Database as SqlDatabase;

use super::resources::ResourceStore;
use crate::NodeGroup;

/// The stores that a Node opens for services. Each store belongs to one service.
#[derive(Clone)]
pub struct NodeStores {
    pub(super) identity: SqlDatabase,
    pub(super) signing_keys: Arc<KvDatabase>,
    pub(super) policy: SqlDatabase,
    pub(super) group: Arc<NodeGroup>,
    pub(super) resources: Arc<ResourceStore>,
}

impl NodeStores {
    /// Opens the service stores of a standalone Node. Each file has the layout that the service
    /// uses without a Node, so a stopped deployment moves to a Node with a file copy.
    ///
    /// # Errors
    /// Returns an error if a store cannot be opened.
    pub fn open(
        root: &Path,
        group: Arc<NodeGroup>,
        resources: Arc<ResourceStore>,
    ) -> io::Result<Self> {
        let directory = root.join("services");
        fs::create_dir_all(&directory)?;
        #[cfg(unix)]
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
        let file = |store: Store| directory.join(store.name()).with_extension("redb");
        let sql = |store: Store| SqlDatabase::open(file(store)).map_err(io::Error::other);
        Ok(Self {
            identity: sql(Store::Identity)?,
            signing_keys: KvDatabase::open_shared(
                &open_private_storage(&file(Store::SigningKeys))?,
                "idp-private-keys",
            )
            .map(Arc::new)
            .map_err(io::Error::other)?,
            policy: sql(Store::Policy)?,
            group,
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
