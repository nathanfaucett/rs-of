use std::sync::Arc;

use device_service::HostedControlPlane;
use management_service::LocalPermissions;

use crate::management_permission_client::ManagementPermissionClient;
use crate::native_oauth2_service::NativeOAuth2Service;

#[derive(Clone)]
pub struct RouterState {
    pub ui_base_uri: String,
    pub api_base_uri: String,
    pub service_audience: String,
    pub engine: ofdb_sql::Client,
    pub oauth2_service: Arc<NativeOAuth2Service>,
    pub hosted_control_plane: Option<Arc<HostedControlPlane>>,
    pub local_permissions: Option<Arc<LocalPermissions>>,
    pub management_permissions: Option<Arc<ManagementPermissionClient>>,
}

impl RouterState {
    pub fn new(
        ui_base_uri: impl Into<String>,
        api_base_uri: impl Into<String>,
        engine: ofdb_sql::Client,
        oauth2_service: Arc<NativeOAuth2Service>,
    ) -> Self {
        let ui_base_uri = ui_base_uri.into();
        let api_base_uri = api_base_uri.into();
        Self {
            ui_base_uri,
            api_base_uri: api_base_uri.clone(),
            service_audience: api_base_uri,
            engine,
            oauth2_service,
            hosted_control_plane: None,
            local_permissions: None,
            management_permissions: None,
        }
    }

    #[must_use]
    pub fn with_local_permissions(mut self, client: LocalPermissions) -> Self {
        self.local_permissions = Some(Arc::new(client));
        self
    }

    #[must_use]
    pub fn with_management_permissions(mut self, client: ManagementPermissionClient) -> Self {
        self.management_permissions = Some(Arc::new(client));
        self
    }

    #[must_use]
    pub fn with_service_audience(mut self, audience: impl Into<String>) -> Self {
        self.service_audience = audience.into();
        self
    }

    #[must_use]
    pub fn with_hosted_control_plane(mut self, control_plane: Arc<HostedControlPlane>) -> Self {
        self.hosted_control_plane = Some(control_plane);
        self
    }
}
