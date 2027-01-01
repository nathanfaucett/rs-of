use std::sync::Arc;

use device_service::ManagementPermissionClient;
use management_service::LocalPermissions;
use of_model::idp::contract::{
    error_response::ErrorResponse, permission_evaluation::PermissionEvaluationRequest,
};

/// Management's permission decisions, in this process or over HTTP.
#[derive(Clone)]
#[allow(missing_debug_implementations, reason = "holds a credential")]
pub enum Permissions {
    Local(LocalPermissions),
    Management(Arc<ManagementPermissionClient>),
}

impl Permissions {
    pub(super) async fn evaluate(
        &self,
        request: &PermissionEvaluationRequest,
    ) -> Result<bool, ErrorResponse> {
        match self {
            Self::Local(permissions) => permissions
                .evaluate(request)
                .await
                .map_err(ErrorResponse::from),
            Self::Management(client) => Box::pin(client.evaluate(request)).await,
        }
    }
}
