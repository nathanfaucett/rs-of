use std::time::{SystemTime, UNIX_EPOCH};

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use data_node::{Member, PendingInvite};
use of_model::{
    contract::principal_type::PrincipalType,
    device::contract::{
        ConfirmDeviceRequest, Device, DeviceInvitation, DeviceList, DeviceRequest,
        InviteDeviceResponse, RenameDeviceRequest, SyncRule,
    },
    id::Id,
    idp::contract::{
        error_code::ErrorCode,
        error_response::ErrorResponse,
        permission_evaluation::{IdentityAction, IdentityResource, PermissionTarget},
        service_scopes::MANAGEMENT_DEVICE_LIST_SCOPE,
    },
};

use crate::router::{
    api_error::ApiError,
    middleware::{
        device_authorization::{DeviceAuthorization, validate_token},
        device_permission::require_identity_permission,
    },
    state::RouterState,
};

const MAX_NAME_BYTES: usize = 512;
const MAX_RULE_IDS: usize = 256;

#[utoipa::path(
    get,
    path = "/devices",
    description = "Lists the trusted Nodes and the open invitations. A User needs the Installation permission management.devices.read. A service Client needs the scope management.device.list, and gets no invitations.",
    responses(
        (status = 200, description = "Trusted Nodes and open invitations", body = DeviceList),
        (status = 401, description = "Invalid access token"),
        (status = 403, description = "Permission denied")
    ),
    security(("authorization" = []))
)]
pub async fn list_devices(
    State(state): State<RouterState>,
    headers: HeaderMap,
) -> Result<Json<DeviceList>, ApiError> {
    let claims = validate_token(&state, &headers).await?;
    let service = claims.principal_type == PrincipalType::Client
        && claims.aud == state.storage_audience
        && claims
            .scope
            .iter()
            .any(|scope| scope == MANAGEMENT_DEVICE_LIST_SCOPE);
    if !service {
        let actor = DeviceAuthorization::from_claims(&claims, &state.api_base_uri)?;
        authorize(&state, &actor, IdentityAction::DevicesRead, None).await?;
    }
    let devices = state
        .nodes
        .members()
        .await?
        .into_iter()
        .map(device)
        .collect::<Result<_, _>>()?;
    let invitations = if service {
        Vec::new()
    } else {
        state
            .nodes
            .invitations()
            .await?
            .into_iter()
            .map(invitation)
            .collect::<Result<_, _>>()?
    };
    Ok(Json(DeviceList {
        devices,
        invitations,
    }))
}

#[utoipa::path(
    post,
    path = "/devices",
    description = "Creates a one-time invitation for one new Node. It expires after five minutes. Requires the Installation permission management.devices.enroll.",
    responses(
        (status = 200, description = "Invitation to give to the new Node", body = InviteDeviceResponse),
        (status = 401, description = "Invalid access token"),
        (status = 403, description = "Permission denied"),
        (status = 409, description = "Too many open invitations")
    ),
    security(("authorization" = []))
)]
pub async fn invite_device(
    State(state): State<RouterState>,
    actor: DeviceAuthorization,
) -> Result<Json<InviteDeviceResponse>, ApiError> {
    authorize(&state, &actor, IdentityAction::DevicesEnroll, None).await?;
    let invite = state.nodes.invite().await?;
    Ok(Json(InviteDeviceResponse {
        id: parse_id(&invite.id)?,
        invitation: invite.code,
        expires_at: seconds(invite.expires_at),
    }))
}

#[utoipa::path(
    post,
    path = "/devices/{id}/confirm",
    description = "Adds the Node that used an invitation, after a person compared its key. The new Node then gets the group. Requires the Installation permission management.devices.enroll.",
    params(("id" = String, Path, description = "Invitation ID")),
    request_body = ConfirmDeviceRequest,
    responses(
        (status = 204, description = "The Node is trusted and has the group"),
        (status = 400, description = "Invalid Sync Rule"),
        (status = 401, description = "Invalid access token"),
        (status = 403, description = "Permission denied"),
        (status = 404, description = "No Node with this key waits on this invitation"),
        (status = 409, description = "The Node is already a member, or did not complete pairing")
    ),
    security(("authorization" = []))
)]
pub async fn confirm_device(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: DeviceAuthorization,
    Json(request): Json<ConfirmDeviceRequest>,
) -> Result<StatusCode, ApiError> {
    authorize(&state, &actor, IdentityAction::DevicesEnroll, Some(id)).await?;
    let (applications, users) = rule_ids(&request.rule)?;
    state
        .nodes
        .confirm(id.to_string(), request.public_key, applications, users)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    patch,
    path = "/devices/{id}",
    description = "Renames a Node. Requires the Installation permission management.devices.rename.",
    params(("id" = String, Path, description = "Device ID")),
    request_body = RenameDeviceRequest,
    responses(
        (status = 204, description = "Node renamed"),
        (status = 400, description = "Invalid name"),
        (status = 401, description = "Invalid access token"),
        (status = 403, description = "Permission denied"),
        (status = 404, description = "Node is not a member")
    ),
    security(("authorization" = []))
)]
pub async fn rename_device(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: DeviceAuthorization,
    Json(request): Json<RenameDeviceRequest>,
) -> Result<StatusCode, ApiError> {
    authorize(&state, &actor, IdentityAction::DevicesRename, Some(id)).await?;
    let name = request.name.trim();
    if name.is_empty() || name.len() > MAX_NAME_BYTES || name.chars().any(char::is_control) {
        return Err(
            invalid("Device name must be 1 to 512 bytes without control characters").into(),
        );
    }
    state.nodes.rename(id.to_string(), name.to_owned()).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    put,
    path = "/devices/{id}/rule",
    description = "Sets the Sync Rule of a Node. Two empty lists remove the limit. Requires the Installation permission management.devices.set_rule.",
    params(("id" = String, Path, description = "Device ID")),
    request_body = SyncRule,
    responses(
        (status = 204, description = "Sync Rule stored"),
        (status = 400, description = "Invalid Sync Rule"),
        (status = 401, description = "Invalid access token"),
        (status = 403, description = "Permission denied"),
        (status = 404, description = "Node is not a member"),
        (status = 409, description = "The services use this Node, so it cannot be limited")
    ),
    security(("authorization" = []))
)]
pub async fn set_device_rule(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: DeviceAuthorization,
    Json(rule): Json<SyncRule>,
) -> Result<StatusCode, ApiError> {
    authorize(&state, &actor, IdentityAction::DevicesSetRule, Some(id)).await?;
    let (applications, users) = rule_ids(&rule)?;
    state
        .nodes
        .set_rule(id.to_string(), applications, users)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/devices/{id}",
    description = "Removes a Node, or withdraws an open invitation. The removed Node keeps the data it has. Requires the Installation permission management.devices.revoke.",
    params(("id" = String, Path, description = "Device ID or invitation ID")),
    responses(
        (status = 204, description = "Node removed or invitation withdrawn"),
        (status = 401, description = "Invalid access token"),
        (status = 403, description = "Permission denied"),
        (status = 404, description = "Node is not a member"),
        (status = 409, description = "The services use this Node, so it cannot be removed")
    ),
    security(("authorization" = []))
)]
pub async fn remove_device(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: DeviceAuthorization,
) -> Result<StatusCode, ApiError> {
    authorize(&state, &actor, IdentityAction::DevicesRevoke, Some(id)).await?;
    state.nodes.remove(id.to_string()).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn authorize(
    state: &RouterState,
    actor: &DeviceAuthorization,
    action: IdentityAction,
    id: Option<Id>,
) -> Result<(), ErrorResponse> {
    require_identity_permission(
        state,
        actor,
        action,
        PermissionTarget::Installation {
            resource: IdentityResource::Device { id },
        },
    )
    .await
}

fn device(member: Member) -> Result<Device, ErrorResponse> {
    let ids = |ids: &[String]| {
        ids.iter()
            .map(|id| parse_id(id))
            .collect::<Result<Vec<_>, _>>()
    };
    Ok(Device {
        id: parse_id(&member.id)?,
        rule: SyncRule {
            applications: ids(&member.applications)?,
            users: ids(&member.users)?,
        },
        public_key: member.public_key,
        name: member.name,
        holds_data_outside_rule: member.holds_data_outside_rule,
        services_node: member.local,
    })
}

fn invitation(pending: PendingInvite) -> Result<DeviceInvitation, ErrorResponse> {
    Ok(DeviceInvitation {
        id: parse_id(&pending.id)?,
        expires_at: seconds(pending.expires_at),
        request: pending.request.map(|(key, name)| DeviceRequest {
            public_key: key.to_string(),
            name,
        }),
    })
}

fn rule_ids(rule: &SyncRule) -> Result<(Vec<String>, Vec<String>), ErrorResponse> {
    let ids = |ids: &[Id]| {
        let mut unique = ids.to_vec();
        unique.sort_unstable();
        unique.dedup();
        if unique.len() != ids.len() || ids.len() > MAX_RULE_IDS || ids.iter().any(Id::is_nil) {
            return Err(invalid(
                "A Sync Rule takes up to 256 different Applications and 256 different Users",
            ));
        }
        Ok(unique.iter().map(ToString::to_string).collect())
    };
    Ok((ids(&rule.applications)?, ids(&rule.users)?))
}

fn parse_id(id: &str) -> Result<Id, ErrorResponse> {
    id.parse()
        .map_err(|_error| ErrorResponse::new(ErrorCode::ServerError))
}

fn seconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|time| i64::try_from(time.as_secs()).ok())
        .unwrap_or(0)
}

fn invalid(reason: &str) -> ErrorResponse {
    ErrorResponse::new(ErrorCode::InvalidRequest).with_description(reason)
}
