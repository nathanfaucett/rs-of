use std::sync::Arc;

#[cfg(feature = "network")]
use data_node::NodeGroup;

use crate::{DeviceClient, idp_client::IdpClient};
use management_service::{
    ManagementService,
    ofdb::{DbPermissionRepo, DbRoleRepo},
};
use of_model::id::Id;

#[derive(Clone)]
pub struct RouterState {
    pub api_base_uri: String,
    pub idp_client: Option<IdpClient>,
    pub device_client: Option<DeviceClient>,
    /// The Node that the services use in this process.
    #[cfg(feature = "network")]
    pub node_group: Option<Arc<NodeGroup>>,
    pub endpoint_id: String,
    pub management_application_id: Option<Id>,
    pub management_service: Option<Arc<ManagementService<DbPermissionRepo, DbRoleRepo>>>,
}

impl RouterState {
    pub fn new(api_base_uri: impl Into<String>, endpoint_id: impl Into<String>) -> Self {
        Self {
            api_base_uri: api_base_uri.into(),
            idp_client: None,
            device_client: None,
            #[cfg(feature = "network")]
            node_group: None,
            endpoint_id: endpoint_id.into(),
            management_application_id: None,
            management_service: None,
        }
    }

    #[must_use]
    pub fn with_management_policy(
        mut self,
        service: ManagementService<DbPermissionRepo, DbRoleRepo>,
        application_id: Id,
    ) -> Self {
        self.management_service = Some(Arc::new(service));
        self.management_application_id = Some(application_id);
        self
    }

    #[must_use]
    pub fn with_idp_client(mut self, idp_client: IdpClient) -> Self {
        self.idp_client = Some(idp_client);
        self
    }

    #[must_use]
    pub fn with_device_client(mut self, device_client: DeviceClient) -> Self {
        self.device_client = Some(device_client);
        self
    }

    #[cfg(feature = "network")]
    #[must_use]
    pub fn with_node_group(mut self, group: Arc<NodeGroup>) -> Self {
        self.node_group = Some(group);
        self
    }
}
