use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use of_model::server::storage::resources::{CreateResourceRequest, DatabaseDetailResponse};
use of_model::storage::database_resource::{DatabaseId, DatabaseResource};
use of_model::storage::resource_catalog::ResourceKind;

use super::{ResourceState, authorization, authorize_response, namespace};

use crate::router::resource_access::{authorize_resource_action, recheck_resource_action};

const KIND: ResourceKind = ResourceKind::Kv;
const AUDIENCE: &str = ResourceKind::Kv.storage_audience();

#[utoipa::path(
    post,
    path = "/storage/kv/create",
    request_body = CreateResourceRequest,
    responses(
        (status = 201, description = "KV Resource created", body = DatabaseResource),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit writes"),
        (status = 503, description = "Storage runtime or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn create_kv(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Json(request): Json<CreateResourceRequest>,
) -> Result<(StatusCode, Json<DatabaseResource>), StatusCode> {
    let (scope, _, can_write) =
        namespace(authorization(&state, &headers, AUDIENCE).await?, AUDIENCE)?;
    if !can_write {
        return Err(StatusCode::FORBIDDEN);
    }
    let (resource, _) = state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .create_kv(&scope, request.name)
        .map_err(|error| {
            log::error!("Storage KV creation failed: {error}");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    authorize_response(&state, &headers, &scope, AUDIENCE, true).await?;
    Ok((StatusCode::CREATED, Json(resource)))
}

#[utoipa::path(
    get,
    path = "/storage/kv",
    responses(
        (status = 200, description = "Namespace KV Resources", body = [DatabaseResource]),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit reads"),
        (status = 503, description = "Storage runtime or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn list_kv(
    State(state): State<ResourceState>,
    headers: HeaderMap,
) -> Result<Json<Vec<DatabaseResource>>, StatusCode> {
    let (scope, can_read, _) =
        namespace(authorization(&state, &headers, AUDIENCE).await?, AUDIENCE)?;
    if !can_read {
        return Err(StatusCode::FORBIDDEN);
    }
    let resources = state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .list_kv(&scope)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    authorize_response(&state, &headers, &scope, AUDIENCE, false).await?;
    Ok(Json(resources))
}

#[utoipa::path(
    get,
    path = "/storage/kv/{id}",
    params(("id" = String, Path, description = "KV Resource ID")),
    responses(
        (status = 200, description = "KV Resource", body = DatabaseDetailResponse),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit reads"),
        (status = 404, description = "KV Resource not found"),
        (status = 503, description = "Storage runtime or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn get_kv(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<DatabaseDetailResponse>, StatusCode> {
    let database_id = DatabaseId::parse_str(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let auth = authorization(&state, &headers, AUDIENCE).await?;
    let scope = authorize_resource_action(&state, &auth, KIND, database_id, false)
        .await?
        .owner;
    let resource = state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .get_kv(&scope, database_id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    recheck_resource_action(&state, &headers, &auth, &scope, KIND, database_id, false).await?;
    resource
        .map(|resource| {
            Json(DatabaseDetailResponse {
                id: resource.id,
                name: resource.name,
                application_id: scope.application_id.to_string(),
            })
        })
        .ok_or(StatusCode::NOT_FOUND)
}

#[utoipa::path(
    delete,
    path = "/storage/kv/{id}",
    params(("id" = String, Path, description = "KV Resource ID")),
    responses(
        (status = 204, description = "KV Resource tombstoned"),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit writes"),
        (status = 404, description = "KV Resource not found"),
        (status = 503, description = "Storage runtime or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn delete_kv(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let database_id = DatabaseId::parse_str(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let auth = authorization(&state, &headers, AUDIENCE).await?;
    let access = authorize_resource_action(&state, &auth, KIND, database_id, true).await?;
    if access.member_role.is_some() {
        return Err(StatusCode::FORBIDDEN);
    }
    let (scope, _, _) = namespace(auth, AUDIENCE)?;
    let deleted = state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .delete_kv(&access.owner, database_id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    authorize_response(&state, &headers, &scope, AUDIENCE, true).await?;
    if !deleted {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(StatusCode::NO_CONTENT)
}
