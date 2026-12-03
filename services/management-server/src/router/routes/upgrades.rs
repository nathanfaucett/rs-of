use axum::{extract::State, http::StatusCode};
use management_service::service::{PERMISSIONS_WRITE_PERMISSION, ROLES_WRITE_PERMISSION};
use of_model::idp::contract::{error_code::ErrorCode, error_response::ErrorResponse};

use crate::router::{
    middleware::management_authorization::ManagementAuthorization, state::RouterState,
};

use super::roles::require_application_permission;

#[utoipa::path(
    post,
    path = "/upgrades/storage-catalog",
    responses((status = 204, description = "Storage catalog permission upgrade applied")),
    security(("authorization" = []))
)]
pub(crate) async fn upgrade_storage_catalog_permission(
    State(state): State<RouterState>,
    authorization: ManagementAuthorization,
) -> Result<StatusCode, ErrorResponse> {
    let application_id = authorization.application_id;
    if state
        .management_service
        .installation_policy_application()
        .await
        .map_err(ErrorResponse::from)?
        != application_id
    {
        return Err(ErrorResponse::new(ErrorCode::AccessDenied));
    }
    require_application_permission(
        state.management_service.as_ref(),
        &authorization,
        application_id,
        ROLES_WRITE_PERMISSION,
    )
    .await?;
    require_application_permission(
        state.management_service.as_ref(),
        &authorization,
        application_id,
        PERMISSIONS_WRITE_PERMISSION,
    )
    .await?;
    state
        .management_service
        .upgrade_storage_catalog_permission(application_id)
        .await
        .map_err(ErrorResponse::from)?;
    Ok(StatusCode::NO_CONTENT)
}
