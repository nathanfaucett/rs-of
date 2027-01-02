use std::{io, sync::Arc};

use db::{Service, Store};

use super::resources::ResourceStore;
use crate::{NodeGroup, account_stores::AccountStores};

/// The stores that a Node opens for services. Each store belongs to one service.
#[derive(Clone)]
pub struct NodeStores {
    pub accounts: Arc<AccountStores>,
    pub group: Arc<NodeGroup>,
    pub resources: Arc<ResourceStore>,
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
