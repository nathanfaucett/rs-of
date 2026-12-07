use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use of_model::{
    contract::{principal_type::PrincipalType, token_type::TokenType, token_use::TokenUse},
    id::Id,
    idp::contract::permission_evaluation::{
        IdentityAction, IdentityResource, MANAGEMENT_APPLICATION_URI, PermissionEvaluationRequest,
        PermissionSubject, PermissionTarget,
    },
    server::storage::selection::{SqlSelection, SqlSelectionListResponse, SqlSelectionQuery},
    storage::database_resource::DatabaseId,
};

use crate::device_client::DeviceIdentityFailure;

use super::resources::ResourceState;

#[utoipa::path(
    put,
    path = "/storage/sql-selections",
    request_body = SqlSelection,
    responses(
        (status = 204, description = "Desired SQL Selection stored"),
        (status = 400, description = "Invalid Selection tuple"),
        (status = 401, description = "Invalid Management session"),
        (status = 403, description = "Management or Device policy denied"),
        (status = 404, description = "Device or exact SQL Resource not found"),
        (status = 503, description = "Identity, Management, Device, or Storage unavailable")
    ),
    security(("authorization" = [])),
    tag = "selections"
)]
pub async fn create_sql_selection(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    selection: Result<Json<SqlSelection>, axum::extract::rejection::JsonRejection>,
) -> Result<StatusCode, StatusCode> {
    let Json(selection) = selection.map_err(|_| StatusCode::BAD_REQUEST)?;
    validate_selection(&selection)?;
    management_actor(&state, &headers).await?;
    require_device(&state, selection.device_id).await?;
    let scope = scope(selection.user_id, selection.application_id)?;
    let databases = state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    if databases
        .get(&scope, selection.resource_id)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .is_none()
    {
        return Err(StatusCode::NOT_FOUND);
    }
    databases
        .selections()
        .set(selection.device_id, &scope, selection.resource_id, true)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get,
    path = "/storage/sql-selections",
    params(SqlSelectionQuery),
    responses(
        (status = 200, description = "Current desired SQL Selections", body = SqlSelectionListResponse),
        (status = 400, description = "Invalid Selection namespace"),
        (status = 401, description = "Invalid Management session"),
        (status = 403, description = "Management or Device policy denied"),
        (status = 404, description = "Device not found"),
        (status = 503, description = "Identity, Management, Device, or Storage unavailable")
    ),
    security(("authorization" = [])),
    tag = "selections"
)]
pub async fn list_sql_selections(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Query(query): Query<SqlSelectionQuery>,
) -> Result<Json<SqlSelectionListResponse>, StatusCode> {
    validate_query(&query)?;
    let actor = management_actor(&state, &headers).await?;
    require_device(&state, query.device_id).await?;
    let scope = scope(query.user_id, query.application_id)?;
    let databases = state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let items = databases
        .selections()
        .list(query.device_id, &scope)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .into_iter()
        .filter_map(
            |selection| match databases.get(&scope, selection.resource_id) {
                Ok(Some(_)) => Some(Ok(selection)),
                Ok(None) => None,
                Err(_) => Some(Err(StatusCode::SERVICE_UNAVAILABLE)),
            },
        )
        .collect::<Result<Vec<_>, _>>()?;
    require_management_permission(&state, actor).await?;
    require_device(&state, query.device_id).await?;
    Ok(Json(SqlSelectionListResponse { items }))
}

#[utoipa::path(
    delete,
    path = "/storage/sql-selections/{device_id}/{user_id}/{application_id}/{resource_id}",
    params(
        ("device_id" = String, Path, description = "Approved Device record ID"),
        ("user_id" = String, Path, description = "Exact Resource owner subject"),
        ("application_id" = String, Path, description = "Exact Application namespace"),
        ("resource_id" = String, Path, description = "SQL Resource ID")
    ),
    responses(
        (status = 204, description = "Desired SQL Selection removed"),
        (status = 400, description = "Invalid Selection tuple"),
        (status = 401, description = "Invalid Management session"),
        (status = 403, description = "Management or Device policy denied"),
        (status = 404, description = "Device or exact SQL Resource not found"),
        (status = 503, description = "Identity, Management, Device, or Storage unavailable")
    ),
    security(("authorization" = [])),
    tag = "selections"
)]
pub async fn delete_sql_selection(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path((device_id, user_id, application_id, resource_id)): Path<(Id, Id, Id, DatabaseId)>,
) -> Result<StatusCode, StatusCode> {
    let selection = SqlSelection {
        device_id,
        user_id,
        application_id,
        resource_id,
    };
    validate_selection(&selection)?;
    management_actor(&state, &headers).await?;
    require_device(&state, selection.device_id).await?;
    let scope = scope(selection.user_id, selection.application_id)?;
    let databases = state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    if databases
        .get(&scope, selection.resource_id)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .is_none()
    {
        return Err(StatusCode::NOT_FOUND);
    }
    databases
        .selections()
        .set(selection.device_id, &scope, selection.resource_id, false)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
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

async fn require_device(state: &ResourceState, device_id: Id) -> Result<(), StatusCode> {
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
        Ok(())
    } else {
        Err(StatusCode::FORBIDDEN)
    }
}

fn validate_selection(selection: &SqlSelection) -> Result<(), StatusCode> {
    if selection.device_id.is_nil()
        || selection.user_id.is_nil()
        || selection.application_id.is_nil()
        || selection.resource_id.is_nil()
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(())
}

fn validate_query(query: &SqlSelectionQuery) -> Result<(), StatusCode> {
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
        .map_or(0, |duration| duration.as_secs().min(i64::MAX as u64) as i64)
}
