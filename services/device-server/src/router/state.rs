#![allow(clippy::redundant_pub_crate, reason = "public API for router state")]
use std::sync::Arc;

use device_service::HostedControlPlane;

use management_service::ManagementService;
use management_service::ofdb::DbPermissionRepo;
use management_service::ofdb::DbRoleRepo;

type DbPermission = DbPermissionRepo;
type DbRole = DbRoleRepo;

pub(crate) type ManagementRouterService = ManagementService<DbPermission, DbRole>;

#[allow(missing_debug_implementations, reason = "contains non-Debug fields")]
#[derive(Clone)]
pub struct RouterState {
    pub(crate) api_base_uri: String,
    pub(crate) management_service: Arc<ManagementRouterService>,

    pub(crate) control_plane: Arc<HostedControlPlane>,
    pub(crate) storage_audience: String,
}

impl RouterState {
    pub fn new(
        api_base_uri: impl Into<String>,
        management_service: Arc<ManagementRouterService>,
        control_plane: Arc<HostedControlPlane>,
        storage_audience: impl Into<String>,
    ) -> Self {
        Self {
            api_base_uri: api_base_uri.into(),
            management_service,
            control_plane,
            storage_audience: storage_audience.into(),
        }
    }
}
