use std::io::ErrorKind;
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    routing::{delete, get, post, put},
};
use file_system::resource::FileSystemId;
use file_system::resource::FileSystemResource;
use iroh::EndpointId;
use of_model::contract::{
    principal_type::PrincipalType, token_type::TokenType, token_use::TokenUse,
};
use of_model::id::Id;
use of_model::idp::contract::permission_evaluation::{
    IdentityAction, IdentityResource, MANAGEMENT_APPLICATION_URI, PermissionEvaluationRequest,
    PermissionSubject, PermissionTarget,
};
use of_model::server::storage::resources::{
    CreateResourceRequest, EnsureDatabaseRequest, ResourceDetail, ResourceListEntry,
    ResourceMemberRole, ResourceSummary, StorageInventoryEntry, StorageInventoryQuery,
    StorageInventoryResponse,
};
use of_model::storage::database_resource::DatabaseId;
use of_model::storage::namespace::StorageNamespace as ModelStorageNamespace;
use of_model::storage::resource_catalog::ResourceKind;
use storage_service::MemberRole;
use storage_service::database_runtime::DatabaseRuntime;
use storage_service::scoped_file_system::ScopedFileSystemRuntime;

use crate::router::{
    resource_access::{
        authorize_resource_action, recheck_resource_action, resolve_catalog_resource,
        resolve_resource_access,
    },
    state::RouterState,
    storage_authorization::{
        StorageAuthorization, StorageAuthorizationError, authorize_storage_token,
        inspect_storage_token_read_only, scoped_file_system_socket_router,
    },
};

#[path = "kv.rs"]
pub(super) mod kv;
#[path = "sql.rs"]
pub mod sql;

#[allow(
    private_interfaces,
    reason = "ResourceState is internal to router module"
)]
#[derive(Clone)]
pub struct ResourceState {
    pub router: RouterState,
    pub databases: Option<Arc<DatabaseRuntime>>,
    pub file_systems: Option<Arc<ScopedFileSystemRuntime<EndpointId>>>,
    pub metadata_checkpoints: super::filesystem_sync::MetadataCheckpoints,
    pub native_policy: super::native_policy::NativePolicyState,
    #[cfg(feature = "network")]
    pub(crate) joined_policy: Option<(
        EndpointId,
        crate::local_replication_authorizer::LocalReplicationAuthorizer,
    )>,
    pub(crate) readiness: crate::replica_readiness::ExchangeTracker,
}

impl ResourceState {
    pub(crate) fn new(
        router: RouterState,
        databases: Option<Arc<DatabaseRuntime>>,
        file_systems: Option<Arc<ScopedFileSystemRuntime<EndpointId>>>,
        readiness: crate::replica_readiness::ExchangeTracker,
    ) -> Self {
        Self {
            router,
            databases,
            file_systems,
            metadata_checkpoints: super::filesystem_sync::MetadataCheckpoints::default(),
            native_policy: super::native_policy::NativePolicyState::default(),
            #[cfg(feature = "network")]
            joined_policy: None,
            readiness,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct StorageNamespace {
    pub(super) user_sub: String,
    pub(super) application_id: Id,
}

impl ModelStorageNamespace for StorageNamespace {
    fn user_sub(&self) -> &str {
        &self.user_sub
    }

    fn application_id(&self) -> Id {
        self.application_id
    }
}

#[utoipa::path(put, path = "/storage/databases/ensure", request_body = EnsureDatabaseRequest,
    responses((status = 200, description = "Created or reopened explicit logical database", body = ResourceSummary),
    (status = 400, description = "Invalid creation key", body = sql::DatabaseFailure),
    (status = 401, description = "Invalid authorization", body = sql::DatabaseFailure),
    (status = 403, description = "Write denied", body = sql::DatabaseFailure),
    (status = 409, description = "Local copy fenced", body = sql::DatabaseFailure),
    (status = 410, description = "Identity tombstoned", body = sql::DatabaseFailure),
    (status = 413, description = "Request exceeds 256 KiB", body = sql::DatabaseFailure),
    (status = 422, description = "Malformed request", body = sql::DatabaseFailure),
    (status = 503, description = "Content unavailable", body = sql::DatabaseFailure)),
    security(("authorization" = [])),
    tag = "resources")]
/// Ensures a database exists, creating it if necessary.
///
/// # Errors
///
/// Returns an error if the authorization fails, the caller lacks write permission,
/// the request is malformed, the creation key is invalid, or the database service is unavailable.
pub async fn ensure_database(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    request: Result<Json<EnsureDatabaseRequest>, JsonRejection>,
) -> Result<Json<ResourceSummary>, sql::SqlError> {
    let (scope, _, can_write) = namespace(
        authorization(&state, &headers, "storage:databases")
            .await
            .map_err(sql::status)?,
        "storage:databases",
    )
    .map_err(sql::status)?;
    if !can_write {
        return Err(sql::status(StatusCode::FORBIDDEN));
    }
    let Json(request) = request.map_err(|error| sql::status(error.status()))?;
    let resource = state
        .databases
        .as_ref()
        .ok_or_else(|| sql::status(StatusCode::SERVICE_UNAVAILABLE))?
        .ensure(&scope, &request.creation_key, request.name)
        .map_err(|error| {
            sql::status(match error.kind() {
                ErrorKind::InvalidInput => StatusCode::BAD_REQUEST,
                ErrorKind::AlreadyExists => StatusCode::GONE,
                ErrorKind::PermissionDenied => StatusCode::CONFLICT,
                _ => StatusCode::SERVICE_UNAVAILABLE,
            })
        })?;
    authorize_response(&state, &headers, &scope, "storage:databases", true)
        .await
        .map_err(sql::status)?;
    Ok(Json(resource.into()))
}

pub fn resource_router(
    router: RouterState,
    databases: Option<Arc<DatabaseRuntime>>,
    file_systems: Option<Arc<ScopedFileSystemRuntime<EndpointId>>>,
) -> Router {
    resource_router_with_readiness(
        router,
        databases,
        file_systems,
        crate::replica_readiness::ExchangeTracker::default(),
    )
}

pub(crate) fn resource_router_with_readiness(
    router: RouterState,
    databases: Option<Arc<DatabaseRuntime>>,
    file_systems: Option<Arc<ScopedFileSystemRuntime<EndpointId>>>,
    readiness: crate::replica_readiness::ExchangeTracker,
) -> Router {
    let state = ResourceState::new(router, databases, file_systems, readiness);
    let mut router = Router::new()
        .merge(super::grants::router())
        .route("/storage/catalog/resources", get(list_storage_inventory))
        .route(
            "/storage/native/replication/policy/challenge",
            post(super::native_policy::native_replication_challenge),
        )
        .route(
            "/storage/native/replication/policy",
            post(super::native_policy::native_replication_policy),
        )
        .route(
            "/storage/selections",
            get(super::selections::list_selections).put(super::selections::create_selection),
        )
        .route(
            "/storage/selections/{device_id}/{user_id}/{application_id}/{resource_kind}/{resource_id}",
            delete(super::selections::delete_selection),
        )
        .route("/storage/kv", get(kv::list_kv).post(kv::create_kv))
        .route("/storage/kv/{id}", get(kv::get_kv).delete(kv::delete_kv))
        .route("/storage/databases/ensure", put(ensure_database))
        .route(
            "/storage/databases/by-creation-key",
            get(get_database_by_creation_key),
        )
        .route(
            "/storage/databases/{database_id}/sql",
            post(sql::execute_sql),
        )
        .route("/storage/databases/changes", post(sql::check_sql_changes))
        .layer(DefaultBodyLimit::max(256 * 1024))
        .route(
            "/storage/databases",
            post(create_database).get(list_databases),
        )
        .route(
            "/storage/databases/{database_id}",
            get(get_database).delete(delete_database),
        )
        .route(
            "/storage/filesystems",
            post(create_file_system).get(list_file_systems),
        )
        .route("/storage/filesystems/by-name", put(ensure_file_system_by_name))
        .route(
            "/storage/filesystems/{filesystem_id}",
            get(get_file_system).delete(delete_file_system),
        )
        .route(
            "/storage/filesystems/{filesystem_id}/changes",
            get(get_file_system_watermark),
        )
        .route(
            "/storage/filesystems/{filesystem_id}/residency",
            get(super::residency::get_file_system_residency)
                .put(super::residency::put_file_system_residency),
        )
        .route(
            "/storage/filesystems/{filesystem_id}/sync",
            get(super::filesystem_sync::upgrade_file_system_sync),
        )
        .with_state(state.clone());
    if let (Some(idp_client), Some(file_systems)) = (state.router.idp_client, state.file_systems) {
        router = router.merge(scoped_file_system_socket_router(
            idp_client,
            file_systems,
            state.databases,
        ));
    }
    router
}

pub async fn authorization(
    state: &ResourceState,
    headers: &HeaderMap,
    resource: &str,
) -> Result<StorageAuthorization, StatusCode> {
    resource_authorization(
        state,
        headers,
        (resource == "storage:databases").then_some(true),
    )
    .await
}

async fn resource_authorization(
    state: &ResourceState,
    headers: &HeaderMap,
    read_only_renew: Option<bool>,
) -> Result<StorageAuthorization, StatusCode> {
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|token| !token.is_empty())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let idp_client = state
        .router
        .idp_client
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let auth = match read_only_renew {
        Some(renew) => inspect_storage_token_read_only(idp_client, token, renew).await,
        None => authorize_storage_token(idp_client, token).await,
    }
    .map_err(|error| match error {
        StorageAuthorizationError::InvalidToken => StatusCode::UNAUTHORIZED,
        StorageAuthorizationError::ServiceUnavailable => StatusCode::SERVICE_UNAVAILABLE,
    })?;
    if read_only_renew.is_some() && !auth.is_current() {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(auth)
}

pub fn namespace(
    authorization: StorageAuthorization,
    resource: &str,
) -> Result<(StorageNamespace, bool, bool), StatusCode> {
    if authorization.resource != resource {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let application_id = authorization
        .application_id
        .parse::<Id>()
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    Ok((
        StorageNamespace {
            user_sub: authorization.subject,
            application_id,
        },
        authorization.can_read,
        authorization.can_write,
    ))
}

pub async fn authorize_response(
    state: &ResourceState,
    headers: &HeaderMap,
    scope: &StorageNamespace,
    resource: &str,
    write: bool,
) -> Result<(), StatusCode> {
    let (current_scope, can_read, can_write) =
        namespace(authorization(state, headers, resource).await?, resource)?;
    if &current_scope != scope {
        return Err(StatusCode::UNAUTHORIZED);
    }
    if !(if write { can_write } else { can_read }) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(())
}

#[utoipa::path(
    post,
    path = "/storage/databases",
    request_body = CreateResourceRequest,
    responses(
        (status = 201, description = "Database resource created", body = ResourceSummary),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit writes"),
        (status = 503, description = "Storage runtime or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn create_database(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Json(request): Json<CreateResourceRequest>,
) -> Result<(StatusCode, Json<ResourceSummary>), StatusCode> {
    let (scope, _, can_write) = namespace(
        authorization(&state, &headers, "storage:databases").await?,
        "storage:databases",
    )?;
    if !can_write {
        return Err(StatusCode::FORBIDDEN);
    }
    let (resource, _) = state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .create(&scope, request.name)
        .map_err(|error| {
            log::error!("Storage database creation failed: {error}");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    authorize_response(&state, &headers, &scope, "storage:databases", true).await?;
    Ok((StatusCode::CREATED, Json(resource.into())))
}

#[utoipa::path(
    get,
    path = "/storage/catalog/resources",
    params(StorageInventoryQuery),
    responses(
        (status = 200, description = "Paginated owned and shared Storage Resource metadata", body = StorageInventoryResponse),
        (status = 400, description = "Invalid selectors or page bounds"),
        (status = 401, description = "Invalid Management session"),
        (status = 403, description = "Storage inventory permission denied"),
        (status = 503, description = "Identity, Management, or Storage service unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn list_storage_inventory(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Query(query): Query<StorageInventoryQuery>,
) -> Result<Json<StorageInventoryResponse>, StatusCode> {
    const MAX_LIMIT: u32 = 100;
    if query.user_id.is_nil()
        || query.application_id.is_nil()
        || query.limit == 0
        || query.limit > MAX_LIMIT
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|token| !token.is_empty())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let idp_client = state
        .router
        .idp_client
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let response = idp_client
        .inspect_identity(token)
        .await
        .map_err(|error| match error {
            crate::IdpIntrospectionError::InvalidToken => StatusCode::UNAUTHORIZED,
            crate::IdpIntrospectionError::ServiceUnavailable => StatusCode::SERVICE_UNAVAILABLE,
        })?;
    let claims = response.claims;
    let actor = claims
        .sub
        .parse::<Id>()
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    if claims.r#type != TokenType::Bearer
        || claims.r#use != TokenUse::Access
        || claims.principal_type != PrincipalType::User
        || claims.aud != MANAGEMENT_APPLICATION_URI
        || response.application_id
            != state
                .router
                .management_application_id
                .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
                .to_string()
        || claims.nbf > unix_time_seconds()
        || claims.exp <= unix_time_seconds()
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let management = state
        .router
        .management_service
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let allowed = management
        .evaluate_permission(&PermissionEvaluationRequest {
            request_id: Id::now_v7(),
            subject: PermissionSubject::User { id: actor },
            action: IdentityAction::StorageCatalogRead,
            target: PermissionTarget::Installation {
                resource: IdentityResource::StorageCatalog,
            },
        })
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if !allowed {
        return Err(StatusCode::FORBIDDEN);
    }
    let scope = StorageNamespace {
        user_sub: query.user_id.to_string(),
        application_id: query.application_id,
    };
    let mut resources = Vec::new();
    for kind in [
        ResourceKind::Sql,
        ResourceKind::Kv,
        ResourceKind::FileSystem,
    ] {
        resources.extend(
            list_resources(&state, &scope, kind)
                .await?
                .into_iter()
                .map(|entry| StorageInventoryEntry {
                    id: entry.id,
                    name: entry.name,
                    resource_type: kind,
                    owner_subject: entry.owner_subject,
                    member_role: entry.member_role,
                }),
        );
    }
    resources.sort_by(|left, right| {
        left.id
            .cmp(&right.id)
            .then_with(|| left.resource_type.cmp(&right.resource_type))
    });
    let still_allowed = management
        .evaluate_permission(&PermissionEvaluationRequest {
            request_id: Id::now_v7(),
            subject: PermissionSubject::User { id: actor },
            action: IdentityAction::StorageCatalogRead,
            target: PermissionTarget::Installation {
                resource: IdentityResource::StorageCatalog,
            },
        })
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if !still_allowed {
        return Err(StatusCode::FORBIDDEN);
    }
    let start = usize::try_from(query.offset).map_err(|_| StatusCode::BAD_REQUEST)?;
    let limit = usize::try_from(query.limit).map_err(|_| StatusCode::BAD_REQUEST)?;
    let mut page = resources
        .into_iter()
        .skip(start)
        .take(limit + 1)
        .collect::<Vec<_>>();
    let has_more = page.len() > limit;
    page.truncate(limit);
    Ok(Json(StorageInventoryResponse {
        items: page,
        offset: query.offset,
        limit: query.limit,
        has_more,
    }))
}

async fn list_resources(
    state: &ResourceState,
    scope: &StorageNamespace,
    kind: ResourceKind,
) -> Result<Vec<ResourceListEntry>, StatusCode> {
    let unavailable = StatusCode::SERVICE_UNAVAILABLE;
    let databases = state.databases.as_deref();
    let filesystems = state.file_systems.as_deref();
    let local_entries = match kind {
        ResourceKind::Sql | ResourceKind::Kv => {
            let databases = databases.ok_or(unavailable)?;
            let entries = if kind == ResourceKind::Sql {
                databases.list(scope)
            } else {
                databases.list_kv(scope)
            };
            entries
                .map_err(|_| unavailable)?
                .into_iter()
                .map(|entry| (entry.id, entry.name))
                .collect::<Vec<_>>()
        }
        ResourceKind::FileSystem => filesystems
            .ok_or(unavailable)?
            .list_registered_resources(scope)
            .await
            .map_err(|_| unavailable)?
            .into_iter()
            .map(|entry| (entry.id.as_uuid(), entry.name))
            .collect(),
    };
    let mut resources = local_entries
        .into_iter()
        .map(|(id, name)| ResourceListEntry {
            id: id.to_string(),
            name,
            owner_subject: None,
            member_role: None,
        })
        .collect::<Vec<_>>();
    if let Some(databases) = databases {
        for (id, _) in databases
            .catalog()
            .grants()
            .for_member(scope.application_id, kind, &scope.user_sub)
            .map_err(|_| unavailable)?
        {
            match resolve_catalog_resource(Some(databases), filesystems, scope, kind, id).await {
                Ok((owner, Some(role), name)) => resources.push(ResourceListEntry {
                    id: id.to_string(),
                    name,
                    owner_subject: Some(owner.user_sub),
                    member_role: Some(match role {
                        MemberRole::ReadOnly => ResourceMemberRole::ReadOnly,
                        MemberRole::ReadWrite => ResourceMemberRole::ReadWrite,
                    }),
                }),
                Ok(_) | Err(StatusCode::NOT_FOUND) => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(resources)
}

#[utoipa::path(
    get,
    path = "/storage/databases",
    responses(
        (status = 200, description = "Owned and shared database Resources", body = [ResourceListEntry]),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit reads"),
        (status = 503, description = "Storage runtime or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn list_databases(
    State(state): State<ResourceState>,
    headers: HeaderMap,
) -> Result<Json<Vec<ResourceListEntry>>, StatusCode> {
    let (scope, can_read, _) = namespace(
        authorization(&state, &headers, "storage:databases").await?,
        "storage:databases",
    )?;
    if !can_read {
        return Err(StatusCode::FORBIDDEN);
    }
    let resources = list_resources(&state, &scope, ResourceKind::Sql).await?;
    authorize_response(&state, &headers, &scope, "storage:databases", false).await?;
    Ok(Json(resources))
}

#[derive(serde::Deserialize)]
pub struct DatabaseCreationLookup {
    creation_key: String,
}

#[utoipa::path(
    get,
    path = "/storage/databases/by-creation-key",
    params(("creation_key" = String, Query, description = "Exact database creation key in the signed-in namespace")),
    responses(
        (status = 200, description = "Existing keyed database Resource", body = ResourceSummary),
        (status = 400, description = "Invalid creation key"),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit reads"),
        (status = 404, description = "No live keyed database Resource"),
        (status = 503, description = "Storage runtime, authority, or initializing Resource unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn get_database_by_creation_key(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Query(query): Query<DatabaseCreationLookup>,
) -> Result<Json<ResourceSummary>, StatusCode> {
    let (scope, can_read, _) = namespace(
        resource_authorization(&state, &headers, Some(true)).await?,
        "storage:databases",
    )?;
    if !can_read {
        return Err(StatusCode::FORBIDDEN);
    }
    let resource = state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .get_by_creation_key(&scope, &query.creation_key)
        .map_err(|error| {
            if error.kind() == ErrorKind::InvalidInput {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::SERVICE_UNAVAILABLE
            }
        })?;
    let auth = resource_authorization(&state, &headers, Some(false)).await?;
    let (current, can_read, _) = namespace(auth.clone(), "storage:databases")?;
    if current != scope || !can_read {
        return Err(StatusCode::FORBIDDEN);
    }
    let resource = resource.ok_or(StatusCode::NOT_FOUND)?;
    let access = resolve_resource_access(
        state.databases.as_deref(),
        None,
        &auth,
        ResourceKind::Sql,
        resource.id,
    )
    .await?;
    if access.member_role.is_some() {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(Json(resource.into()))
}

#[utoipa::path(
    get,
    path = "/storage/databases/{database_id}",
    params(("database_id" = String, Path, description = "Database resource ID")),
    responses(
        (status = 200, description = "Database resource", body = ResourceDetail),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit reads"),
        (status = 404, description = "Database resource not found"),
        (status = 503, description = "Storage runtime or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn get_database(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<ResourceDetail>, StatusCode> {
    let database_id = DatabaseId::parse_str(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let auth = authorization(&state, &headers, "storage:databases").await?;
    if !namespace(auth.clone(), "storage:databases")?.1 {
        return Err(StatusCode::FORBIDDEN);
    }
    let databases = state.databases.as_deref();
    let access =
        resolve_resource_access(databases, None, &auth, ResourceKind::Sql, database_id).await?;
    let resource = databases
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .get(&access.owner, database_id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let current = authorization(&state, &headers, "storage:databases").await?;
    if current.subject != auth.subject || current.application_id != auth.application_id {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let current =
        resolve_resource_access(databases, None, &current, ResourceKind::Sql, database_id).await?;
    if !current.can_read || current.owner != access.owner {
        return Err(StatusCode::FORBIDDEN);
    }
    resource
        .map(|resource| {
            Json(ResourceDetail {
                id: resource.id.to_string(),
                name: resource.name,
                application_id: access.owner.application_id.to_string(),
            })
        })
        .ok_or(StatusCode::NOT_FOUND)
}

#[utoipa::path(
    delete,
    path = "/storage/databases/{database_id}",
    params(("database_id" = String, Path, description = "Database resource ID")),
    responses(
        (status = 204, description = "Database resource tombstoned"),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit writes"),
        (status = 404, description = "Database resource not found"),
        (status = 503, description = "Storage runtime or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn delete_database(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let database_id = DatabaseId::parse_str(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let auth = authorization(&state, &headers, "storage:databases").await?;
    let (scope, _, can_write) = namespace(auth.clone(), "storage:databases")?;
    if !can_write {
        return Err(StatusCode::FORBIDDEN);
    }
    let databases = state.databases.as_deref();
    match resolve_resource_access(databases, None, &auth, ResourceKind::Sql, database_id).await {
        Ok(access) if access.member_role.is_none() => {
            databases
                .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
                .delete(&access.owner, database_id)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        }
        Ok(_) => return Err(StatusCode::FORBIDDEN),
        // DELETE has always been a no-op for missing or foreign identities.
        Err(StatusCode::NOT_FOUND) => {}
        Err(error) => return Err(error),
    }
    authorize_response(&state, &headers, &scope, "storage:databases", true).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post,
    path = "/storage/filesystems",
    request_body = CreateResourceRequest,
    responses(
        (status = 201, description = "Filesystem resource created", body = ResourceSummary),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit writes"),
        (status = 503, description = "Storage runtime or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn create_file_system(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Json(request): Json<CreateResourceRequest>,
) -> Result<(StatusCode, Json<ResourceSummary>), StatusCode> {
    let (scope, _, can_write) = namespace(
        authorization(&state, &headers, "storage:filesystems").await?,
        "storage:filesystems",
    )?;
    if !can_write {
        return Err(StatusCode::FORBIDDEN);
    }
    let resource = state
        .file_systems
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .create_resource(&scope, request.name)
        .await
        .map_err(|error| {
            log::error!("Storage filesystem creation failed: {error}");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    authorize_response(&state, &headers, &scope, "storage:filesystems", true).await?;
    Ok((StatusCode::CREATED, Json(file_system_response(resource))))
}

#[utoipa::path(
    put,
    path = "/storage/filesystems/by-name",
    request_body(content = CreateResourceRequest, description = "A non-empty name is required. Matching is exact and case-sensitive."),
    responses(
        (status = 200, description = "Created or reopened filesystem resource", body = ResourceSummary),
        (status = 400, description = "Missing or empty filesystem name"),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit writes"),
        (status = 409, description = "More than one live filesystem has this name"),
        (status = 503, description = "Storage runtime, catalog, or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn ensure_file_system_by_name(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Json(request): Json<CreateResourceRequest>,
) -> Result<Json<ResourceSummary>, StatusCode> {
    let resource = "storage:filesystems";
    let (scope, _, can_write) =
        namespace(authorization(&state, &headers, resource).await?, resource)?;
    if !can_write {
        return Err(StatusCode::FORBIDDEN);
    }
    let name = request.name.ok_or(StatusCode::BAD_REQUEST)?;
    let filesystem = state
        .file_systems
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .ensure_resource_by_name(&scope, name)
        .await
        .map_err(|error| match error.kind() {
            ErrorKind::InvalidInput => StatusCode::BAD_REQUEST,
            ErrorKind::AlreadyExists => StatusCode::CONFLICT,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        })?;
    authorize_response(&state, &headers, &scope, resource, true).await?;
    Ok(Json(file_system_response(filesystem)))
}

#[utoipa::path(
    get,
    path = "/storage/filesystems",
    responses(
        (status = 200, description = "Owned and shared filesystem Resources", body = [ResourceListEntry]),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit reads"),
        (status = 503, description = "Storage runtime or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn list_file_systems(
    State(state): State<ResourceState>,
    headers: HeaderMap,
) -> Result<Json<Vec<ResourceListEntry>>, StatusCode> {
    let (scope, can_read, _) = namespace(
        authorization(&state, &headers, "storage:filesystems").await?,
        "storage:filesystems",
    )?;
    if !can_read {
        return Err(StatusCode::FORBIDDEN);
    }
    let resources = list_resources(&state, &scope, ResourceKind::FileSystem).await?;
    authorize_response(&state, &headers, &scope, "storage:filesystems", false).await?;
    Ok(Json(resources))
}

#[utoipa::path(
    get,
    path = "/storage/filesystems/{filesystem_id}",
    params(("filesystem_id" = String, Path, description = "Filesystem resource ID")),
    responses(
        (status = 200, description = "Filesystem resource", body = ResourceDetail),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit reads"),
        (status = 404, description = "Filesystem resource not found"),
        (status = 503, description = "Storage runtime or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn get_file_system(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<ResourceDetail>, StatusCode> {
    let kind = ResourceKind::FileSystem;
    let auth = authorization(&state, &headers, kind.storage_audience()).await?;
    if !namespace(auth.clone(), kind.storage_audience())?.1 {
        return Err(StatusCode::FORBIDDEN);
    }
    let filesystem_id = FileSystemId::parse(&id).map_err(|_| StatusCode::NOT_FOUND)?;
    let id = filesystem_id.as_uuid();
    let scope = authorize_resource_action(&state, &auth, kind, id, false)
        .await?
        .owner;
    let resource = state
        .file_systems
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .catalog_entry(&scope, filesystem_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .filter(|entry| !entry.deleted)
        .map(|entry| entry.resource);
    recheck_resource_action(&state, &headers, &auth, &scope, kind, id, false).await?;
    resource
        .map(|resource| {
            Json(ResourceDetail {
                id: resource.id.as_uuid().to_string(),
                name: resource.name,
                application_id: scope.application_id.to_string(),
            })
        })
        .ok_or(StatusCode::NOT_FOUND)
}

#[utoipa::path(
    get,
    path = "/storage/filesystems/{filesystem_id}/changes",
    params(("filesystem_id" = String, Path, description = "File System Resource ID")),
    responses(
        (status = 200, description = "Opaque change watermark for browser sync", body = String),
        (status = 401, description = "Invalid Storage authorization"),
        (status = 403, description = "Sync access denied"),
        (status = 404, description = "File System Resource not found"),
        (status = 503, description = "Local copy or authorization unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn get_file_system_watermark(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<String, StatusCode> {
    let kind = ResourceKind::FileSystem;
    let auth = authorization(&state, &headers, kind.storage_audience()).await?;
    let (_, read, write) = namespace(auth.clone(), kind.storage_audience())?;
    if !(read && write) {
        return Err(StatusCode::FORBIDDEN);
    }
    let id = FileSystemId::parse(&id).map_err(|_| StatusCode::NOT_FOUND)?;
    let scope = authorize_resource_action(&state, &auth, kind, id.as_uuid(), true)
        .await?
        .owner;
    let unavailable = StatusCode::SERVICE_UNAVAILABLE;
    let file_systems = state.file_systems.as_ref().ok_or(unavailable)?;
    let fs = file_systems
        .open_resource(&scope, id)
        .await
        .map_err(|_| unavailable)?;
    let watermark = fs.change_watermark().await.map_err(|_| unavailable)?;
    recheck_resource_action(&state, &headers, &auth, &scope, kind, id.as_uuid(), true).await?;
    file_systems
        .require_local_copy(&scope, id)
        .map_err(|_| unavailable)?;
    Ok(watermark)
}

#[utoipa::path(
    delete,
    path = "/storage/filesystems/{filesystem_id}",
    params(("filesystem_id" = String, Path, description = "Filesystem resource ID")),
    responses(
        (status = 204, description = "Filesystem resource tombstoned"),
        (status = 401, description = "Invalid storage authorization"),
        (status = 403, description = "Token does not permit writes"),
        (status = 404, description = "Filesystem resource not found"),
        (status = 503, description = "Storage runtime or IdP unavailable")
    ),
    security(("authorization" = [])),
    tag = "resources"
)]
pub async fn delete_file_system(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let kind = ResourceKind::FileSystem;
    let audience = kind.storage_audience();
    let auth = authorization(&state, &headers, audience).await?;
    let (scope, _, can_write) = namespace(auth.clone(), audience)?;
    if !can_write {
        return Err(StatusCode::FORBIDDEN);
    }
    let filesystem_id = FileSystemId::parse(&id).map_err(|_| StatusCode::NOT_FOUND)?;
    let access =
        authorize_resource_action(&state, &auth, kind, filesystem_id.as_uuid(), true).await?;
    if access.member_role.is_some() {
        return Err(StatusCode::FORBIDDEN);
    }
    let deleted = state
        .file_systems
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
        .delete_resource(&access.owner, filesystem_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    authorize_response(&state, &headers, &scope, "storage:filesystems", true).await?;
    if deleted {
        state.readiness.clear(
            &access.owner.user_sub,
            access.owner.application_id,
            kind,
            filesystem_id.as_uuid(),
        );
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(StatusCode::NOT_FOUND)
    }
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
fn file_system_response(resource: FileSystemResource) -> ResourceSummary {
    ResourceSummary {
        id: resource.id.as_uuid().to_string(),
        name: resource.name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use axum::{body::Body, http::Request};
    use of_model::storage::namespace::StorageNamespace;
    use tower::ServiceExt;

    #[derive(Clone)]
    #[allow(dead_code, reason = "Test type used in trait impl")]
    struct TestNamespace {
        user_sub: String,
        application_id: Id,
    }

    impl StorageNamespace for TestNamespace {
        fn user_sub(&self) -> &str {
            &self.user_sub
        }
        fn application_id(&self) -> Id {
            self.application_id
        }
    }

    fn router() -> Router {
        resource_router(
            RouterState::new("https://test.example", "endpoint"),
            None,
            None,
        )
    }

    #[tokio::test]
    async fn rejects_missing_bearer_token() {
        let response = router()
            .oneshot(
                Request::builder()
                    .uri("/storage/databases")
                    .method("GET")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn inventory_requires_both_selectors_and_a_bounded_limit() {
        for uri in [
            "/storage/catalog/resources",
            "/storage/catalog/resources?user_id=00000000-0000-0000-0000-000000000001&application_id=00000000-0000-0000-0000-000000000002&limit=101",
        ] {
            let response = router()
                .oneshot(
                    Request::builder()
                        .uri(uri)
                        .method("GET")
                        .body(Body::empty())
                        .expect("valid request"),
                )
                .await
                .expect("router response");
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        }
    }

    #[tokio::test]
    async fn fails_closed_when_idp_client_is_not_configured() {
        let response = router()
            .oneshot(
                Request::builder()
                    .uri("/storage/databases")
                    .method("GET")
                    .header(AUTHORIZATION, "Bearer token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
}
