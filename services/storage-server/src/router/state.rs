#[cfg(feature = "network")]
use crate::local_replication_authorizer::LocalReplicationAuthorizer;
use std::sync::Arc;

use crate::{device_client::DeviceClient, idp_client::IdpClient};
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
    pub endpoint_id: String,
    pub management_application_id: Option<Id>,
    pub management_service: Option<Arc<ManagementService<DbPermissionRepo, DbRoleRepo>>>,
    #[cfg(feature = "network")]
    pub(crate) local_replication_authorizer: Option<LocalReplicationAuthorizer>,
}

impl RouterState {
    pub fn new(api_base_uri: impl Into<String>, endpoint_id: impl Into<String>) -> Self {
        Self {
            api_base_uri: api_base_uri.into(),
            idp_client: None,
            device_client: None,
            endpoint_id: endpoint_id.into(),
            management_application_id: None,
            management_service: None,
            #[cfg(feature = "network")]
            local_replication_authorizer: None,
        }
    }

    pub fn with_management_policy(
        mut self,
        service: ManagementService<DbPermissionRepo, DbRoleRepo>,
        application_id: Id,
    ) -> Self {
        self.management_service = Some(Arc::new(service));
        self.management_application_id = Some(application_id);
        self
    }

    pub fn with_idp_client(mut self, idp_client: IdpClient) -> Self {
        self.idp_client = Some(idp_client);
        self
    }

    #[cfg(feature = "network")]
    pub(crate) fn with_local_replication_authorizer(
        mut self,
        authorizer: LocalReplicationAuthorizer,
    ) -> Self {
        self.local_replication_authorizer = Some(authorizer);
        self
    }

    pub fn with_device_client(mut self, device_client: DeviceClient) -> Self {
        self.device_client = Some(device_client);
        self
    }
}
