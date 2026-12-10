#![allow(
    clippy::map_err_ignore,
    reason = "error conversion without original error preservation"
)]
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use of_model::id::Id;
use of_model::idp::contract::error_code::ErrorCode;
use of_model::idp::contract::error_response::ErrorResponse;
use of_model::idp::contract::permission_evaluation::{
    IdentityAction, IdentityResource, PermissionTarget,
};

use of_model::server::device::device_restriction::DeviceRestriction;

use device_service::DeviceRepo;

use crate::router::{
    middleware::{
        device_authorization::DeviceAuthorization, device_permission::require_identity_permission,
    },
    state::RouterState,
};

async fn authorize_device(
    state: &RouterState,
    actor: &DeviceAuthorization,
    device: Id,
    action: IdentityAction,
) -> Result<(), ErrorResponse> {
    require_identity_permission(
        state,
        actor,
        action,
        PermissionTarget::Installation {
            resource: IdentityResource::Device { id: Some(device) },
        },
    )
    .await?;
    state
        .control_plane
        .get_storage_device_identity(device)
        .await
        .map_err(|_| ErrorResponse::new(ErrorCode::AccessDenied))?;
    Ok(())
}

#[utoipa::path(get, path = "/devices/{device_id}/restriction", params(("device_id" = String, Path, description = "Device record ID")),
    responses((status = 200, description = "Current Device restriction", body = DeviceRestriction)), security(("authorization" = [])))]
pub(crate) async fn get_device_restriction(
    State(state): State<RouterState>,
    Path(device): Path<Id>,
    actor: DeviceAuthorization,
) -> Result<Json<DeviceRestriction>, ErrorResponse> {
    authorize_device(
        &state,
        &actor,
        device,
        IdentityAction::DeviceRestrictionsRead,
    )
    .await?;
    let device = state
        .control_plane
        .device_repo()
        .map_err(|_| ErrorResponse::new(ErrorCode::TemporarilyUnavailable))?
        .get(device)
        .await
        .map_err(ErrorResponse::from)?
        .ok_or_else(|| ErrorResponse::new(ErrorCode::NotFound))?;
    Ok(Json(DeviceRestriction {
        admin_allowed: device.admin_allowed,
    }))
}

#[utoipa::path(put, path = "/devices/{device_id}/restriction", params(("device_id" = String, Path, description = "Device record ID")), request_body = DeviceRestriction,
    responses((status = 204, description = "Device restriction updated")), security(("authorization" = [])))]
pub(crate) async fn put_device_restriction(
    State(state): State<RouterState>,
    Path(device): Path<Id>,
    actor: DeviceAuthorization,
    Json(request): Json<DeviceRestriction>,
) -> Result<StatusCode, ErrorResponse> {
    authorize_device(
        &state,
        &actor,
        device,
        IdentityAction::DeviceRestrictionsUpdate,
    )
    .await?;
    if !state
        .control_plane
        .device_repo()
        .map_err(|_| ErrorResponse::new(ErrorCode::TemporarilyUnavailable))?
        .set_admin_allowed(device, request.admin_allowed)
        .await
        .map_err(ErrorResponse::from)?
    {
        return Err(ErrorResponse::new(ErrorCode::AccessDenied));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use of_model::server::device::device_restriction::DeviceRestriction;

    #[test]
    fn malformed_restriction_is_not_a_policy_update() {
        for body in [
            "{}",
            "{\"adminAllowed\":\"true\"}",
            "{\"adminAllowed\":true,\"ownerSubject\":\"forged\"}",
        ] {
            serde_json::from_str::<DeviceRestriction>(body).unwrap_err();
        }
    }
}
