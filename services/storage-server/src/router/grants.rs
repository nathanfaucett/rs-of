use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use data_node::resources::api::{
    ClaimGrant, GetGrant, GrantsOnResource, GrantsToMember, List, PutGrant, RemoveGrant,
    SubmitGrantKey, WrapGrant,
};
use of_model::{
    id::Id,
    server::storage::resources::{ResourceGrantState, ResourceMemberRole},
    storage::resource_catalog::ResourceKind,
};
use serde::{Deserialize, Serialize};
use storage_service::{
    GrantState, MAX_WRAPPED_KEY_BYTES, MemberRole, ResourceGrant, ResourceOwner,
};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use super::{
    resource_access::resolve_catalog_resource,
    resources::{ResourceState, authorization, namespace},
};

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct PutResourceGrantRequest {
    #[schema(min_length = 1, max_length = 255)]
    member_subject: String,
    role: ResourceMemberRole,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct SubmitResourceGrantPublicKeyRequest {
    /// Standard padded Base64 encoding of 1–65536 opaque bytes.
    public_key: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct WrapResourceGrantRequest {
    #[schema(min_length = 1, max_length = 255)]
    member_subject: String,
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
    public_key: String,
    wrapped_key: String,
    state: ResourceGrantState,
}

fn routes() -> OpenApiRouter<ResourceState> {
    OpenApiRouter::new()
        .routes(routes!(list_resource_grants))
        .routes(routes!(list_owned_resource_grants, put_resource_grant))
        .routes(routes!(submit_resource_grant_public_key))
        .routes(routes!(wrap_resource_grant))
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
    Ok(scope)
}

/// Requires a live Resource that is shared with the caller.
async fn require_member(
    state: &ResourceState,
    scope: &ResourceOwner,
    kind: ResourceKind,
    id: Id,
) -> Result<(), StatusCode> {
    resolve_catalog_resource(&state.resources, scope, kind, id)
        .await?
        .filter(|resource| resource.role.is_some())
        .map(|_| ())
        .ok_or(StatusCode::NOT_FOUND)
}

async fn require_owner(
    state: &ResourceState,
    headers: &HeaderMap,
    kind: ResourceKind,
    id: Id,
    write: bool,
) -> Result<ResourceOwner, StatusCode> {
    let scope = caller(state, headers, kind, write).await?;
    resolve_catalog_resource(&state.resources, &scope, kind, id)
        .await?
        .filter(|resource| resource.role.is_none())
        .map(|_| scope)
        .ok_or(StatusCode::NOT_FOUND)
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
        public_key: STANDARD.encode(grant.public_key),
        wrapped_key: STANDARD.encode(grant.wrapped_key),
        state: match grant.state {
            GrantState::Pending => ResourceGrantState::Pending,
            GrantState::Keyed => ResourceGrantState::Keyed,
            GrantState::Ready => ResourceGrantState::Ready,
            GrantState::Claimed => ResourceGrantState::Claimed,
        },
    }
}

fn grant_subject(subject: &str, caller: &str) -> Result<String, StatusCode> {
    if subject == caller
        || matches!(subject.trim(), "" | "." | "..")
        || subject.len() > 255
        || subject.chars().any(char::is_control)
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(subject.to_string())
}

fn opaque_key(value: &str) -> Result<Vec<u8>, StatusCode> {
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
    let resources = &state.resources;
    let owned = resources
        .call(List {
            owner: scope.clone(),
            kind,
        })
        .await
        .map_err(unavailable)?;
    let mut result = Vec::new();
    for resource in owned {
        let grants = resources
            .call(GrantsOnResource {
                application_id: scope.application_id,
                kind,
                id: resource.id,
            })
            .await
            .map_err(unavailable)?;
        result.extend(
            grants
                .into_iter()
                .map(|grant| response(&scope, resource.id, grant)),
        );
    }
    let shared = resources
        .call(GrantsToMember {
            application_id: scope.application_id,
            kind,
            member: scope.user_sub.clone(),
        })
        .await
        .map_err(unavailable)?;
    for (id, grant) in shared {
        if let Some(resource) = resolve_catalog_resource(resources, &scope, kind, id).await? {
            result.push(response(&resource.owner, id, grant));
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
        state
            .resources
            .call(GrantsOnResource {
                application_id: scope.application_id,
                kind,
                id,
            })
            .await
            .map_err(unavailable)?
            .into_iter()
            .map(|grant| response(&scope, id, grant))
            .collect(),
    ))
}

#[utoipa::path(put, path = "/storage/grants/{kind}/{resource_id}",
    params(("kind" = ResourceKind, Path), ("resource_id" = String, Path, format = Uuid)), request_body = PutResourceGrantRequest,
    responses((status = 204, description = "Grant stored as pending with no key material"), (status = 400), (status = 401), (status = 403), (status = 404),
        (status = 413), (status = 415), (status = 422), (status = 503)), security(("authorization" = [])), tag = "resource-grants")]
async fn put_resource_grant(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path((kind, id)): Path<(ResourceKind, Id)>,
    request: Result<Json<PutResourceGrantRequest>, JsonRejection>,
) -> Result<StatusCode, StatusCode> {
    let scope = require_owner(&state, &headers, kind, id, true).await?;
    let Json(request) = request.map_err(|error| error.status())?;
    state
        .resources
        .call(PutGrant {
            application_id: scope.application_id,
            kind,
            id,
            grant: ResourceGrant {
                member_subject: grant_subject(&request.member_subject, &scope.user_sub)?,
                role: match request.role {
                    ResourceMemberRole::ReadOnly => MemberRole::ReadOnly,
                    ResourceMemberRole::ReadWrite => MemberRole::ReadWrite,
                },
                public_key: Vec::new(),
                wrapped_key: Vec::new(),
                state: GrantState::Pending,
            },
        })
        .await
        .map_err(unavailable)?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(put, path = "/storage/grants/{kind}/{resource_id}/public-key",
    params(("kind" = ResourceKind, Path), ("resource_id" = String, Path, format = Uuid)), request_body = SubmitResourceGrantPublicKeyRequest,
    responses((status = 204, description = "Member public key bound to the caller's grant"), (status = 400), (status = 401), (status = 403), (status = 404),
        (status = 409), (status = 413), (status = 415), (status = 422), (status = 503)), security(("authorization" = [])), tag = "resource-grants")]
async fn submit_resource_grant_public_key(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path((kind, id)): Path<(ResourceKind, Id)>,
    request: Result<Json<SubmitResourceGrantPublicKeyRequest>, JsonRejection>,
) -> Result<StatusCode, StatusCode> {
    let scope = caller(&state, &headers, kind, true).await?;
    require_member(&state, &scope, kind, id).await?;
    let Json(request) = request.map_err(|error| error.status())?;
    if !state
        .resources
        .call(SubmitGrantKey {
            application_id: scope.application_id,
            kind,
            id,
            member: scope.user_sub,
            key: opaque_key(&request.public_key)?,
        })
        .await
        .map_err(unavailable)?
    {
        return Err(StatusCode::CONFLICT);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(put, path = "/storage/grants/{kind}/{resource_id}/wrapped-key",
    params(("kind" = ResourceKind, Path), ("resource_id" = String, Path, format = Uuid)), request_body = WrapResourceGrantRequest,
    responses((status = 204, description = "Wrapped vault key stored on the grant"), (status = 400), (status = 401), (status = 403), (status = 404),
        (status = 409), (status = 413), (status = 415), (status = 422), (status = 503)), security(("authorization" = [])), tag = "resource-grants")]
async fn wrap_resource_grant(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path((kind, id)): Path<(ResourceKind, Id)>,
    request: Result<Json<WrapResourceGrantRequest>, JsonRejection>,
) -> Result<StatusCode, StatusCode> {
    let scope = require_owner(&state, &headers, kind, id, true).await?;
    let Json(request) = request.map_err(|error| error.status())?;
    let member = grant_subject(&request.member_subject, &scope.user_sub)?;
    let resources = &state.resources;
    if resources
        .call(GetGrant {
            application_id: scope.application_id,
            kind,
            id,
            member: member.clone(),
        })
        .await
        .map_err(unavailable)?
        .is_none()
    {
        return Err(StatusCode::NOT_FOUND);
    }
    if !resources
        .call(WrapGrant {
            application_id: scope.application_id,
            kind,
            id,
            member,
            key: opaque_key(&request.wrapped_key)?,
        })
        .await
        .map_err(unavailable)?
    {
        return Err(StatusCode::CONFLICT);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(put, path = "/storage/grants/{kind}/{resource_id}/claim",
    params(("kind" = ResourceKind, Path), ("resource_id" = String, Path, format = Uuid)),
    responses((status = 204, description = "Caller's ready grant claimed"), (status = 401), (status = 403), (status = 404),
        (status = 409), (status = 503)), security(("authorization" = [])), tag = "resource-grants")]
async fn claim_resource_grant(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path((kind, id)): Path<(ResourceKind, Id)>,
) -> Result<StatusCode, StatusCode> {
    let scope = caller(&state, &headers, kind, true).await?;
    require_member(&state, &scope, kind, id).await?;
    if !state
        .resources
        .call(ClaimGrant {
            application_id: scope.application_id,
            kind,
            id,
            member: scope.user_sub,
        })
        .await
        .map_err(unavailable)?
    {
        return Err(StatusCode::CONFLICT);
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
    state
        .resources
        .call(RemoveGrant {
            application_id: scope.application_id,
            kind,
            id,
            member,
        })
        .await
        .map_err(unavailable)?;
    Ok(StatusCode::NO_CONTENT)
}
