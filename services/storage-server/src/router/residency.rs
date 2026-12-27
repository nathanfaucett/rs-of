use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use file_system::resource::FileSystemId;
use iroh::EndpointId;
use of_model::server::storage::residency::{ResidencyMode, ResourceResidency};
use of_model::storage::resource_catalog::ResourceKind;
use storage_service::{ResourceOwner, scoped_file_system::ScopedFileSystemRuntime};

use super::{
    resource_access::{authorize_resource_action, recheck_resource_action},
    resources::{ResourceState, authorization, namespace},
};

const KIND: ResourceKind = ResourceKind::FileSystem;
const AUDIENCE: &str = KIND.storage_audience();

struct ResidencyUpdateError(StatusCode);

impl From<String> for ResidencyUpdateError {
    fn from(error: String) -> Self {
        log::warn!("Storage Residency owner update failed: {error}");
        if error.starts_with(storage_service::scoped_file_system::CONTENT_UNAVAILABLE_PREFIX) {
            Self(StatusCode::SERVICE_UNAVAILABLE)
        } else {
            Self(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

async fn require_target(
    state: &ResourceState,
    runtime: &ScopedFileSystemRuntime<EndpointId>,
    scope: &ResourceOwner,
    id: FileSystemId,
) -> Result<(), StatusCode> {
    #[cfg(feature = "network")]
    if let Some((endpoint, policy)) = &state.joined_policy {
        let selected = policy
            .replica_resources(*endpoint)
            .await
            .map_err(|_| StatusCode::FORBIDDEN)?;
        if !selected.iter().any(|resource| {
            resource.owner_subject == scope.user_sub
                && resource.application_id == scope.application_id.to_string()
                && resource.kind == KIND.policy_kind()
                && resource.resource_id == id.as_uuid().to_string()
        }) {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    #[cfg(not(feature = "network"))]
    let _ = state;
    runtime
        .require_local_copy(scope, id)
        .map_err(|_| StatusCode::CONFLICT)
}

#[utoipa::path(
    get,
    path = "/storage/filesystems/{filesystem_id}/residency",
    params(("filesystem_id" = String, Path, description = "Filesystem resource ID")),
    responses(
        (status = 200, description = "Current local whole-filesystem mode, not content availability", body = ResourceResidency),
        (status = 401, description = "Invalid Storage User authorization"),
        (status = 403, description = "Token does not permit reads"),
        (status = 404, description = "Filesystem not found in the authorized namespace"),
        (status = 409, description = "Local copy unavailable; cleanup must not be bypassed"),
        (status = 500, description = "Owner Residency read failed"),
        (status = 503, description = "Local Storage or identity service unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources::residency"
)]
pub async fn get_file_system_residency(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<ResourceResidency>, StatusCode> {
    let auth = authorization(&state, &headers, AUDIENCE).await?;
    if !namespace(auth.clone(), AUDIENCE)?.1 {
        return Err(StatusCode::FORBIDDEN);
    }
    let id = FileSystemId::parse(&id).map_err(|_| StatusCode::NOT_FOUND)?;
    let scope = authorize_resource_action(&state, &auth, KIND, id.as_uuid(), false)
        .await?
        .owner;
    let runtime = state
        .file_systems
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    require_target(&state, runtime, &scope, id).await?;
    let filesystem = runtime
        .open_resource(&scope, id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mode = match filesystem
        .residency("")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        file_system::Residency::Full => ResidencyMode::Full,
        file_system::Residency::Passthrough => ResidencyMode::Passthrough,
    };
    recheck_resource_action(&state, &headers, &auth, &scope, KIND, id.as_uuid(), false).await?;
    require_target(&state, runtime, &scope, id).await?;
    Ok(Json(ResourceResidency { mode }))
}

#[utoipa::path(
    put,
    path = "/storage/filesystems/{filesystem_id}/residency",
    params(("filesystem_id" = String, Path, description = "Filesystem resource ID")),
    request_body = ResourceResidency,
    responses(
        (status = 204, description = "Local whole-filesystem Residency persisted after Full content materialization"),
        (status = 401, description = "Invalid Storage User authorization"),
        (status = 403, description = "Caller is not the owner or the token does not permit writes"),
        (status = 404, description = "Filesystem not found in the authorized namespace"),
        (status = 409, description = "Local copy unavailable; cleanup must not be bypassed"),
        (status = 500, description = "Owner Residency update failed; retry/read current mode"),
        (status = 503, description = "Local Storage or identity service unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources::residency"
)]
pub async fn put_file_system_residency(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(request): Json<ResourceResidency>,
) -> Result<StatusCode, StatusCode> {
    let auth = authorization(&state, &headers, AUDIENCE).await?;
    if !namespace(auth.clone(), AUDIENCE)?.2 {
        return Err(StatusCode::FORBIDDEN);
    }
    let id = FileSystemId::parse(&id).map_err(|_| StatusCode::NOT_FOUND)?;
    let access = authorize_resource_action(&state, &auth, KIND, id.as_uuid(), true).await?;
    if access.member_role.is_some() {
        return Err(StatusCode::FORBIDDEN);
    }
    let scope = access.owner;
    let runtime = state
        .file_systems
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    require_target(&state, runtime, &scope, id).await?;
    let mode = match request.mode {
        ResidencyMode::Full => file_system::Residency::Full,
        ResidencyMode::Passthrough => file_system::Residency::Passthrough,
    };
    runtime
        .set_resource_residency_checked(&scope, id, mode, || async {
            recheck_resource_action(&state, &headers, &auth, &scope, KIND, id.as_uuid(), true)
                .await
                .map_err(ResidencyUpdateError)?;
            require_target(&state, runtime, &scope, id)
                .await
                .map_err(ResidencyUpdateError)
        })
        .await
        .map_err(|error| error.0)?;
    Ok(StatusCode::NO_CONTENT)
}
