use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use of_model::{
    contract::{principal_type::PrincipalType, token_type::TokenType, token_use::TokenUse},
    device::contract::device_endpoint_identity::DeviceEndpointIdentity,
    id::Id,
    idp::contract::permission_evaluation::{
        IdentityAction, IdentityResource, MANAGEMENT_APPLICATION_URI, PermissionEvaluationRequest,
        PermissionSubject, PermissionTarget,
    },
    server::storage::selection::{
        ReplicaReadiness, Selection, SelectionListResponse, SelectionQuery, SelectionReadiness,
    },
    storage::resource_catalog::ResourceKind,
};

use crate::device_client::DeviceIdentityFailure;
use file_system::resource::FileSystemId;

use super::resources::ResourceState;

#[utoipa::path(
    put,
    path = "/storage/selections",
    request_body = Selection,
    responses(
        (status = 204, description = "Desired Resource Selection stored"),
        (status = 400, description = "Invalid or unsupported Selection tuple"),
        (status = 401, description = "Invalid Management session"),
        (status = 403, description = "Management or Device policy denied"),
        (status = 404, description = "Device or exact Resource not found"),
        (status = 503, description = "Identity, Management, Device, or Storage unavailable")
    ),
    security(("authorization" = [])),
    tag = "selections"
)]
pub async fn create_selection(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    selection: Result<Json<Selection>, axum::extract::rejection::JsonRejection>,
) -> Result<StatusCode, StatusCode> {
    let Json(selection) = selection.map_err(|_| StatusCode::BAD_REQUEST)?;
    validate_selection(&selection)?;
    management_actor(&state, &headers).await?;
    require_device(&state, selection.device_id).await?;
    let scope = scope(selection.user_id, selection.application_id)?;
    if !has_resource(
        &state,
        &scope,
        selection.resource_kind,
        selection.resource_id,
    )
    .await?
    {
        return Err(StatusCode::NOT_FOUND);
    }
    state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .selections()
        .set(
            selection.device_id,
            &scope,
            selection.resource_kind,
            selection.resource_id,
            true,
        )
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/storage/selections",
    params(SelectionQuery),
    responses(
        (status = 200, description = "Current desired Resource Selections", body = SelectionListResponse),
        (status = 400, description = "Invalid Selection namespace"),
        (status = 401, description = "Invalid Management session"),
        (status = 403, description = "Management or Device policy denied"),
        (status = 404, description = "Device not found"),
        (status = 503, description = "Identity, Management, Device, or Storage unavailable")
    ),
    security(("authorization" = [])),
    tag = "selections"
)]
pub async fn list_selections(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Query(query): Query<SelectionQuery>,
) -> Result<Json<SelectionListResponse>, StatusCode> {
    validate_query(&query)?;
    let actor = management_actor(&state, &headers).await?;
    let initial_device = require_device(&state, query.device_id).await?;
    let is_local_device = !state.router.endpoint_id.is_empty()
        && initial_device.endpoint_id == state.router.endpoint_id;
    let scope = scope(query.user_id, query.application_id)?;
    let databases = state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let selections = databases
        .selections()
        .list(query.device_id, &scope)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let mut items = Vec::with_capacity(selections.len());
    let mut readiness = Vec::with_capacity(selections.len());
    for selection in selections {
        if has_resource(
            &state,
            &scope,
            selection.resource_kind,
            selection.resource_id,
        )
        .await?
        {
            let status = if is_local_device {
                crate::replica_readiness::inspect_local_selection(
                    &state.readiness,
                    databases,
                    &scope,
                    selection.resource_kind,
                    selection.resource_id,
                )
                .await
            } else {
                ReplicaReadiness::Unknown
            };
            readiness.push(SelectionReadiness {
                resource_kind: selection.resource_kind,
                resource_id: selection.resource_id,
                readiness: status,
            });
            items.push(selection);
        }
    }
    require_management_permission(&state, actor).await?;
    let final_device = require_device(&state, query.device_id).await?;
    if final_device.endpoint_id != initial_device.endpoint_id {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(Json(SelectionListResponse { items, readiness }))
}

#[utoipa::path(
    delete,
    path = "/storage/selections/{device_id}/{user_id}/{application_id}/{resource_kind}/{resource_id}",
    params(
        ("device_id" = String, Path, description = "Approved Device record ID"),
        ("user_id" = String, Path, description = "Exact Resource owner subject"),
        ("application_id" = String, Path, description = "Exact Application namespace"),
        ("resource_kind" = String, Path, description = "SQL, KV, or filesystem Resource kind"),
        ("resource_id" = String, Path, description = "Exact Resource ID")
    ),
    responses(
        (status = 204, description = "Desired Resource Selection removed"),
        (status = 400, description = "Invalid or unsupported Selection tuple"),
        (status = 401, description = "Invalid Management session"),
        (status = 403, description = "Management or Device policy denied"),
        (status = 404, description = "Device or exact Resource not found"),
        (status = 503, description = "Identity, Management, Device, or Storage unavailable")
    ),
    security(("authorization" = [])),
    tag = "selections"
)]
pub async fn delete_selection(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path((device_id, user_id, application_id, resource_kind, resource_id)): Path<(
        Id,
        Id,
        Id,
        String,
        Id,
    )>,
) -> Result<StatusCode, StatusCode> {
    let selection = Selection {
        device_id,
        user_id,
        application_id,
        resource_kind: parse_resource_kind(&resource_kind)?,
        resource_id,
    };
    validate_selection(&selection)?;
    management_actor(&state, &headers).await?;
    require_device(&state, selection.device_id).await?;
    let scope = scope(selection.user_id, selection.application_id)?;
    if !has_resource(
        &state,
        &scope,
        selection.resource_kind,
        selection.resource_id,
    )
    .await?
    {
        return Err(StatusCode::NOT_FOUND);
    }
    state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .selections()
        .set(
            selection.device_id,
            &scope,
            selection.resource_kind,
            selection.resource_id,
            false,
        )
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    state.readiness.clear(
        &scope.user_sub,
        scope.application_id,
        selection.resource_kind,
        selection.resource_id,
    );
    Ok(StatusCode::NO_CONTENT)
}

async fn management_actor(state: &ResourceState, headers: &HeaderMap) -> Result<Id, StatusCode> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|token| !token.is_empty())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let idp = state
        .router
        .idp_client
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let identity = idp
        .inspect_identity(token)
        .await
        .map_err(|error| match error {
            crate::IdpIntrospectionError::InvalidToken => StatusCode::UNAUTHORIZED,
            crate::IdpIntrospectionError::ServiceUnavailable => StatusCode::SERVICE_UNAVAILABLE,
        })?;
    let actor = identity
        .claims
        .sub
        .parse::<Id>()
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    if identity.claims.r#type != TokenType::Bearer
        || identity.claims.r#use != TokenUse::Access
        || identity.claims.principal_type != PrincipalType::User
        || identity.claims.aud != MANAGEMENT_APPLICATION_URI
        || identity.application_id
            != state
                .router
                .management_application_id
                .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
                .to_string()
        || identity.claims.nbf > unix_time_seconds()
        || identity.claims.exp <= unix_time_seconds()
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    require_management_permission(state, actor).await?;
    Ok(actor)
}

async fn require_management_permission(state: &ResourceState, actor: Id) -> Result<(), StatusCode> {
    let management = state
        .router
        .management_service
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let allowed = management
        .evaluate_permission(&PermissionEvaluationRequest {
            request_id: Id::now_v7(),
            subject: PermissionSubject::User { id: actor },
            action: IdentityAction::StorageSelectionManage,
            target: PermissionTarget::Installation {
                resource: IdentityResource::StorageCatalog,
            },
        })
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if allowed {
        Ok(())
    } else {
        Err(StatusCode::FORBIDDEN)
    }
}

async fn require_device(
    state: &ResourceState,
    device_id: Id,
) -> Result<DeviceEndpointIdentity, StatusCode> {
    let device = state
        .router
        .device_client
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .device_identity_for_selection(device_id)
        .await
        .map_err(|error| match error {
            DeviceIdentityFailure::NotFound => StatusCode::NOT_FOUND,
            DeviceIdentityFailure::Forbidden => StatusCode::FORBIDDEN,
            DeviceIdentityFailure::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        })?;
    if device.admin_allowed {
        Ok(device)
    } else {
        Err(StatusCode::FORBIDDEN)
    }
}

async fn has_resource(
    state: &ResourceState,
    scope: &super::resources::StorageNamespace,
    resource_kind: ResourceKind,
    resource_id: Id,
) -> Result<bool, StatusCode> {
    let databases = state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    match resource_kind {
        ResourceKind::Sql => databases
            .get(scope, resource_id)
            .map(|resource| resource.is_some())
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE),
        ResourceKind::Kv => databases
            .get_kv(scope, resource_id)
            .map(|resource| resource.is_some())
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE),
        ResourceKind::FileSystem => {
            let id =
                FileSystemId::parse(&resource_id.to_string()).map_err(|_| StatusCode::NOT_FOUND)?;
            state
                .file_systems
                .as_ref()
                .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
                .list_registered_resources(scope)
                .await
                .map(|resources| resources.iter().any(|resource| resource.id == id))
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
        }
    }
}

const fn validate_selection(selection: &Selection) -> Result<(), StatusCode> {
    if selection.device_id.is_nil()
        || selection.user_id.is_nil()
        || selection.application_id.is_nil()
        || selection.resource_id.is_nil()
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(())
}

fn parse_resource_kind(value: &str) -> Result<ResourceKind, StatusCode> {
    match value {
        "sql" => Ok(ResourceKind::Sql),
        "kv" => Ok(ResourceKind::Kv),
        "filesystem" => Ok(ResourceKind::FileSystem),
        _ => Err(StatusCode::BAD_REQUEST),
    }
}

const fn validate_query(query: &SelectionQuery) -> Result<(), StatusCode> {
    if query.device_id.is_nil() || query.user_id.is_nil() || query.application_id.is_nil() {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(())
}

fn scope(
    user_id: Id,
    application_id: Id,
) -> Result<super::resources::StorageNamespace, StatusCode> {
    if user_id.is_nil() || application_id.is_nil() {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(super::resources::StorageNamespace {
        user_sub: user_id.to_string(),
        application_id,
    })
}

fn unix_time_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            duration
                .as_secs()
                .min(i64::MAX as u64)
                .try_into()
                .unwrap_or(i64::MAX)
        })
}
