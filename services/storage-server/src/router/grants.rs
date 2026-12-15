use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use file_system::resource::FileSystemId;
use of_model::{id::Id, storage::resource_catalog::ResourceKind};
use serde::{Deserialize, Serialize};
use storage_service::{
    GrantState, MAX_WRAPPED_KEY_BYTES, MemberRole, ResourceGrant, ResourceGrants, ResourceOwner,
    database_runtime::DatabaseRuntime,
};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use super::resources::{ResourceState, authorization, namespace};

#[derive(Clone, Copy, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
enum ResourceMemberRole {
    ReadOnly,
    ReadWrite,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct PutResourceGrantRequest {
    #[schema(min_length = 1, max_length = 255)]
    member_subject: String,
    role: ResourceMemberRole,
    /// Standard padded Base64 encoding of 1–65536 opaque bytes.
    wrapped_key: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct ClaimResourceGrantRequest {
    /// Standard padded Base64 encoding of 1–65536 opaque bytes.
    wrapped_key: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct ResourceGrantResponse {
    #[schema(value_type = String, format = Uuid)]
    resource_id: Id,
    owner_subject: String,
    member_subject: String,
    role: ResourceMemberRole,
    wrapped_key: String,
    claimed: bool,
}

fn routes() -> OpenApiRouter<ResourceState> {
    OpenApiRouter::new()
        .routes(routes!(list_resource_grants))
        .routes(routes!(list_owned_resource_grants, put_resource_grant))
        .routes(routes!(claim_resource_grant))
        .routes(routes!(revoke_resource_grant))
        .layer(DefaultBodyLimit::max(128 * 1024))
}

pub fn router() -> Router<ResourceState> {
    routes().split_for_parts().0
}

pub fn openapi() -> utoipa::openapi::OpenApi {
    routes().split_for_parts().1
}

fn database(state: &ResourceState) -> Result<&DatabaseRuntime, StatusCode> {
    state
        .databases
        .as_deref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)
}

fn store(state: &ResourceState) -> Result<ResourceGrants, StatusCode> {
    Ok(database(state)?.catalog().grants())
}

fn unavailable<T>(_: T) -> StatusCode {
    StatusCode::SERVICE_UNAVAILABLE
}

async fn caller(
    state: &ResourceState,
    headers: &HeaderMap,
    kind: ResourceKind,
    write: bool,
) -> Result<ResourceOwner, StatusCode> {
    let audience = kind.storage_audience();
    let (scope, read, can_write) =
        namespace(authorization(state, headers, audience).await?, audience)?;
    if !(if write { can_write } else { read }) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(ResourceOwner {
        application_id: scope.application_id,
        user_sub: scope.user_sub,
    })
}

async fn indexed_owner(
    state: &ResourceState,
    kind: ResourceKind,
    id: Id,
) -> Result<Option<ResourceOwner>, StatusCode> {
    match kind {
        ResourceKind::Sql | ResourceKind::Kv => database(state)?
            .catalog()
            .owner_scope(kind, id)
            .map_err(unavailable),
        ResourceKind::FileSystem => state
            .file_systems
            .as_ref()
            .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
            .owner_scope(filesystem_id(id)?)
            .await
            .map_err(unavailable),
    }
}

async fn live_owner(
    state: &ResourceState,
    kind: ResourceKind,
    id: Id,
    application: Id,
) -> Result<Option<ResourceOwner>, StatusCode> {
    let Some(owner) = indexed_owner(state, kind, id)
        .await?
        .filter(|owner| owner.application_id == application)
    else {
        return Ok(None);
    };
    Ok(live(state, kind, id, &owner).await?.then_some(owner))
}

fn filesystem_id(id: Id) -> Result<FileSystemId, StatusCode> {
    FileSystemId::parse(&id.to_string()).map_err(|_| StatusCode::NOT_FOUND)
}

async fn live(
    state: &ResourceState,
    kind: ResourceKind,
    id: Id,
    owner: &ResourceOwner,
) -> Result<bool, StatusCode> {
    Ok(match kind {
        ResourceKind::Sql => database(state)?
            .get(owner, id)
            .map_err(unavailable)?
            .is_some(),
        ResourceKind::Kv => database(state)?
            .get_kv(owner, id)
            .map_err(unavailable)?
            .is_some(),
        ResourceKind::FileSystem => {
            let id = filesystem_id(id)?;
            state
                .file_systems
                .as_ref()
                .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
                .catalog_entry(owner, id)
                .await
                .map_err(unavailable)?
                .is_some_and(|entry| !entry.deleted)
        }
    })
}

async fn require_owner(
    state: &ResourceState,
    headers: &HeaderMap,
    kind: ResourceKind,
    id: Id,
    write: bool,
) -> Result<ResourceOwner, StatusCode> {
    let scope = caller(state, headers, kind, write).await?;
    if indexed_owner(state, kind, id).await?.as_ref() != Some(&scope)
        || !live(state, kind, id, &scope).await?
    {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(scope)
}

fn response(owner: &ResourceOwner, resource_id: Id, grant: ResourceGrant) -> ResourceGrantResponse {
    ResourceGrantResponse {
        resource_id,
        owner_subject: owner.user_sub.clone(),
        member_subject: grant.member_subject,
        role: match grant.role {
            MemberRole::ReadOnly => ResourceMemberRole::ReadOnly,
            MemberRole::ReadWrite => ResourceMemberRole::ReadWrite,
        },
        wrapped_key: STANDARD.encode(grant.wrapped_key),
        claimed: grant.state == GrantState::Claimed,
    }
}

fn wrapped_key(value: &str) -> Result<Vec<u8>, StatusCode> {
    if value.is_empty() || value.len() > MAX_WRAPPED_KEY_BYTES.div_ceil(3) * 4 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let key = STANDARD
        .decode(value)
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    if key.is_empty() || key.len() > MAX_WRAPPED_KEY_BYTES {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(key)
}

#[utoipa::path(get, path = "/storage/grants/{kind}",
    params(("kind" = ResourceKind, Path)),
    responses((status = 200, description = "Grants on owned Resources and grants to the caller", body = [ResourceGrantResponse]),
        (status = 401), (status = 403), (status = 503)), security(("authorization" = [])), tag = "resource-grants")]
async fn list_resource_grants(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path(kind): Path<ResourceKind>,
) -> Result<Json<Vec<ResourceGrantResponse>>, StatusCode> {
    let scope = caller(&state, &headers, kind, false).await?;
    let grants = store(&state)?;
    let owned: Vec<Id> = match kind {
        ResourceKind::Sql => database(&state)?
            .list(&scope)
            .map_err(unavailable)?
            .into_iter()
            .map(|resource| resource.id)
            .collect(),
        ResourceKind::Kv => database(&state)?
            .list_kv(&scope)
            .map_err(unavailable)?
            .into_iter()
            .map(|resource| resource.id)
            .collect(),
        ResourceKind::FileSystem => state
            .file_systems
            .as_ref()
            .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
            .list_registered_resources(&scope)
            .await
            .map_err(unavailable)?
            .into_iter()
            .map(|resource| resource.id.as_uuid())
            .collect(),
    };
    let mut result = Vec::new();
    for id in owned {
        if indexed_owner(&state, kind, id).await?.as_ref() != Some(&scope) {
            continue;
        }
        result.extend(
            grants
                .for_resource(scope.application_id, kind, id)
                .map_err(unavailable)?
                .into_iter()
                .map(|grant| response(&scope, id, grant)),
        );
    }
    for (id, grant) in grants
        .for_member(scope.application_id, kind, &scope.user_sub)
        .map_err(unavailable)?
    {
        if let Some(owner) = live_owner(&state, kind, id, scope.application_id).await? {
            result.push(response(&owner, id, grant));
        }
    }
    Ok(Json(result))
}

#[utoipa::path(get, path = "/storage/grants/{kind}/{resource_id}",
    params(("kind" = ResourceKind, Path), ("resource_id" = String, Path, format = Uuid)),
    responses((status = 200, description = "Grants on a Resource owned by the caller", body = [ResourceGrantResponse]),
        (status = 401), (status = 403), (status = 404), (status = 503)), security(("authorization" = [])), tag = "resource-grants")]
async fn list_owned_resource_grants(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path((kind, id)): Path<(ResourceKind, Id)>,
) -> Result<Json<Vec<ResourceGrantResponse>>, StatusCode> {
    let scope = require_owner(&state, &headers, kind, id, false).await?;
    Ok(Json(
        store(&state)?
            .for_resource(scope.application_id, kind, id)
            .map_err(unavailable)?
            .into_iter()
            .map(|grant| response(&scope, id, grant))
            .collect(),
    ))
}

#[utoipa::path(put, path = "/storage/grants/{kind}/{resource_id}",
    params(("kind" = ResourceKind, Path), ("resource_id" = String, Path, format = Uuid)), request_body = PutResourceGrantRequest,
    responses((status = 204, description = "Grant stored as pending"), (status = 400), (status = 401), (status = 403), (status = 404),
        (status = 413), (status = 415), (status = 422), (status = 503)), security(("authorization" = [])), tag = "resource-grants")]
async fn put_resource_grant(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path((kind, id)): Path<(ResourceKind, Id)>,
    request: Result<Json<PutResourceGrantRequest>, JsonRejection>,
) -> Result<StatusCode, StatusCode> {
    let scope = require_owner(&state, &headers, kind, id, true).await?;
    let Json(request) = request.map_err(|error| error.status())?;
    if request.member_subject == scope.user_sub
        || matches!(request.member_subject.trim(), "" | "." | "..")
        || request.member_subject.len() > 255
        || request.member_subject.chars().any(char::is_control)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    store(&state)?
        .put(
            scope.application_id,
            kind,
            id,
            &ResourceGrant {
                member_subject: request.member_subject,
                role: match request.role {
                    ResourceMemberRole::ReadOnly => MemberRole::ReadOnly,
                    ResourceMemberRole::ReadWrite => MemberRole::ReadWrite,
                },
                wrapped_key: wrapped_key(&request.wrapped_key)?,
                state: GrantState::Pending,
            },
        )
        .map_err(unavailable)?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(put, path = "/storage/grants/{kind}/{resource_id}/claim",
    params(("kind" = ResourceKind, Path), ("resource_id" = String, Path, format = Uuid)), request_body = ClaimResourceGrantRequest,
    responses((status = 204, description = "Caller’s grant key replaced without changing its role"), (status = 400), (status = 401), (status = 403),
        (status = 404), (status = 413), (status = 415), (status = 422), (status = 503)), security(("authorization" = [])), tag = "resource-grants")]
async fn claim_resource_grant(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path((kind, id)): Path<(ResourceKind, Id)>,
    request: Result<Json<ClaimResourceGrantRequest>, JsonRejection>,
) -> Result<StatusCode, StatusCode> {
    let scope = caller(&state, &headers, kind, true).await?;
    let grants = store(&state)?;
    if grants
        .get(scope.application_id, kind, id, &scope.user_sub)
        .map_err(unavailable)?
        .is_none()
        || live_owner(&state, kind, id, scope.application_id)
            .await?
            .is_none()
    {
        return Err(StatusCode::NOT_FOUND);
    }
    let Json(request) = request.map_err(|error| error.status())?;
    if !grants
        .claim(
            scope.application_id,
            kind,
            id,
            &scope.user_sub,
            wrapped_key(&request.wrapped_key)?,
        )
        .map_err(unavailable)?
    {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/storage/grants/{kind}/{resource_id}/members/{member_subject}",
    params(("kind" = ResourceKind, Path), ("resource_id" = String, Path, format = Uuid), ("member_subject" = String, Path)),
    responses((status = 204, description = "Grant absent"), (status = 401), (status = 403), (status = 404), (status = 503)),
    security(("authorization" = [])), tag = "resource-grants")]
async fn revoke_resource_grant(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path((kind, id, member)): Path<(ResourceKind, Id, String)>,
) -> Result<StatusCode, StatusCode> {
    let scope = require_owner(&state, &headers, kind, id, true).await?;
    store(&state)?
        .remove(scope.application_id, kind, id, &member)
        .map_err(unavailable)?;
    Ok(StatusCode::NO_CONTENT)
}
