use std::sync::Arc;

use data_node::NodeGroup;
use device_service::HostedControlPlane;
use management_service::ManagementService;
use management_service::ofdb::DbPermissionRepo;
use management_service::ofdb::DbRoleRepo;

pub type ManagementRouterService = ManagementService<DbPermissionRepo, DbRoleRepo>;

#[allow(missing_debug_implementations, reason = "contains non-Debug fields")]
#[derive(Clone)]
pub struct RouterState {
    pub api_base_uri: String,
    pub management_service: Arc<ManagementRouterService>,
    pub control_plane: Arc<HostedControlPlane>,
    /// The group of the Node that this service uses.
    pub nodes: Arc<NodeGroup>,
    pub storage_audience: String,
}
