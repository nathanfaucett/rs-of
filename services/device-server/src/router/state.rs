use std::sync::Arc;

use data_node::NodeGroupClient;
use device_service::HostedControlPlane;

use super::Permissions;

#[allow(missing_debug_implementations, reason = "contains non-Debug fields")]
#[derive(Clone)]
pub struct RouterState {
    pub api_base_uri: String,
    pub permissions: Permissions,
    pub control_plane: Arc<HostedControlPlane>,
    /// The group of the Node that this service uses.
    pub nodes: NodeGroupClient,
    pub storage_audience: String,
}
