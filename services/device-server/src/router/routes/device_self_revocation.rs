#![allow(clippy::clone_on_ref_ptr, reason = "test code clones for convenience")]
#![allow(
    clippy::map_err_ignore,
    reason = "error conversion without original error preservation"
)]
use axum::{Json, extract::State};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use device_service::DeviceEnrollmentService;
use iroh::{EndpointId, Signature};
use of_model::device::contract::device_self_revocation::DeviceSelfRevocationRequest;
use of_model::device::contract::device_self_revocation::device_self_revocation_payload;
use of_model::idp::contract::{error_code::ErrorCode, error_response::ErrorResponse};

use crate::router::state::RouterState;

#[utoipa::path(
    post,
    path = "/devices/revoke-self",
    description = "Revoke the Device identified by its endpoint public key. The signature proves possession of that key. No User token or Management permission is required.",
    request_body = DeviceSelfRevocationRequest,
    responses((status = 200, description = "Device revoked"))
)]
pub(crate) async fn revoke_self(
    State(state): State<RouterState>,
    Json(request): Json<DeviceSelfRevocationRequest>,
) -> Result<(), ErrorResponse> {
    verify_request(&request)?;
    DeviceEnrollmentService::new(
        state
            .control_plane
            .device_repo()
            .map_err(|_| ErrorResponse::new(ErrorCode::TemporarilyUnavailable))?
            .clone(),
    )
    .revoke_self(&request.public_key)
    .await
}

fn verify_request(request: &DeviceSelfRevocationRequest) -> Result<(), ErrorResponse> {
    let public_key = request
        .public_key
        .parse::<EndpointId>()
        .map_err(|_| ErrorResponse::new(ErrorCode::AccessDenied))?;
    if public_key.to_string() != request.public_key {
        return Err(ErrorResponse::new(ErrorCode::AccessDenied));
    }
    let signature = URL_SAFE_NO_PAD
        .decode(&request.signature)
        .map_err(|_| ErrorResponse::new(ErrorCode::AccessDenied))?;
    let signature = Signature::try_from(signature.as_slice())
        .map_err(|_| ErrorResponse::new(ErrorCode::AccessDenied))?;
    public_key
        .verify(
            device_self_revocation_payload(&request.public_key).as_bytes(),
            &signature,
        )
        .map_err(|_| ErrorResponse::new(ErrorCode::AccessDenied))
}
