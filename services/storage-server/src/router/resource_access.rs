use axum::http::{HeaderMap, StatusCode};
use file_system::resource::FileSystemId;
use iroh::EndpointId;
use of_model::{id::Id, storage::resource_catalog::ResourceKind};
use storage_service::{
    MemberRole, ResourceOwner, database_runtime::DatabaseRuntime,
    scoped_file_system::ScopedFileSystemRuntime,
};

use super::{
    resources::{ResourceState, StorageNamespace, authorization, namespace},
    storage_authorization::StorageAuthorization,
};

pub struct ResourceAccess {
    pub owner: ResourceOwner,
    pub member_role: Option<MemberRole>,
    pub can_read: bool,
    pub can_write: bool,
}

/// Resolves a live Resource in the verified caller's Application.
/// A missing member role on success identifies the owner.
///
/// # Errors
/// Unknown Resources, tombstones, and non-members return 404. Invalid or
/// expired authorization returns 401, and catalog failures return 503.
pub async fn resolve_resource_access(
    databases: Option<&DatabaseRuntime>,
    filesystems: Option<&ScopedFileSystemRuntime<EndpointId>>,
    authorization: &StorageAuthorization,
    kind: ResourceKind,
    id: Id,
) -> Result<ResourceAccess, StatusCode> {
    resolve_access(
        databases,
        filesystems,
        authorization,
        kind,
        id,
        kind.storage_audience(),
    )
    .await
}

/// Resolves SQL access authorized by a sync token, not a database API token.
///
/// # Errors
/// Returns the same errors as [`resolve_resource_access`].
#[cfg(feature = "sync")]
pub async fn resolve_sql_sync_access(
    databases: &DatabaseRuntime,
    authorization: &StorageAuthorization,
    id: Id,
) -> Result<ResourceAccess, StatusCode> {
    resolve_access(
        Some(databases),
        None,
        authorization,
        ResourceKind::Sql,
        id,
        "storage:sync",
    )
    .await
}

async fn resolve_access(
    databases: Option<&DatabaseRuntime>,
    filesystems: Option<&ScopedFileSystemRuntime<EndpointId>>,
    authorization: &StorageAuthorization,
    kind: ResourceKind,
    id: Id,
    audience: &str,
) -> Result<ResourceAccess, StatusCode> {
    if !authorization.is_current() {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let (caller, can_read, can_write) = namespace(authorization.clone(), audience)?;
    let (owner, member_role, _) =
        resolve_catalog_resource(databases, filesystems, &caller, kind, id).await?;
    if !authorization.is_current() {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(ResourceAccess {
        owner,
        member_role,
        can_read,
        can_write: can_write && member_role != Some(MemberRole::ReadOnly),
    })
}

pub async fn resolve_catalog_resource(
    databases: Option<&DatabaseRuntime>,
    filesystems: Option<&ScopedFileSystemRuntime<EndpointId>>,
    caller: &StorageNamespace,
    kind: ResourceKind,
    id: Id,
) -> Result<(ResourceOwner, Option<MemberRole>, Option<String>), StatusCode> {
    let unavailable = StatusCode::SERVICE_UNAVAILABLE;
    let missing = StatusCode::NOT_FOUND;
    let owner = match kind {
        ResourceKind::Sql | ResourceKind::Kv => databases
            .ok_or(unavailable)?
            .catalog()
            .owner_scope(kind, id)
            .map_err(|_| unavailable)?,
        ResourceKind::FileSystem => filesystems
            .ok_or(unavailable)?
            .owner_scope(FileSystemId::parse(&id.to_string()).map_err(|_| missing)?)
            .await
            .map_err(|_| unavailable)?,
    }
    .filter(|owner| owner.application_id == caller.application_id)
    .ok_or(missing)?;
    let name = match kind {
        ResourceKind::Sql | ResourceKind::Kv => {
            let databases = databases.ok_or(unavailable)?;
            let entry = if kind == ResourceKind::Sql {
                databases.get(&owner, id)
            } else {
                databases.get_kv(&owner, id)
            };
            entry.map_err(|_| unavailable)?.map(|entry| entry.name)
        }
        ResourceKind::FileSystem => filesystems
            .ok_or(unavailable)?
            .catalog_entry(
                &owner,
                FileSystemId::parse(&id.to_string()).map_err(|_| missing)?,
            )
            .await
            .map_err(|_| unavailable)?
            .filter(|entry| !entry.deleted)
            .map(|entry| entry.resource.name),
    };
    let name = name.ok_or(missing)?;
    let member_role = if owner.user_sub == caller.user_sub {
        None
    } else {
        Some(
            databases
                .ok_or(missing)?
                .catalog()
                .grants()
                .get(owner.application_id, kind, id, &caller.user_sub)
                .map_err(|_| unavailable)?
                .ok_or(missing)?
                .role,
        )
    };
    Ok((owner, member_role, name))
}

pub async fn authorize_resource_action(
    state: &ResourceState,
    auth: &StorageAuthorization,
    kind: ResourceKind,
    id: Id,
    write: bool,
) -> Result<ResourceAccess, StatusCode> {
    let (_, read, token_write) = namespace(auth.clone(), kind.storage_audience())?;
    if !(if write { token_write } else { read }) {
        return Err(StatusCode::FORBIDDEN);
    }
    let access = resolve_resource_access(
        state.databases.as_deref(),
        state.file_systems.as_deref(),
        auth,
        kind,
        id,
    )
    .await?;
    if !(if write {
        access.can_write
    } else {
        access.can_read
    }) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(access)
}

pub async fn recheck_resource_action(
    state: &ResourceState,
    headers: &HeaderMap,
    auth: &StorageAuthorization,
    owner: &ResourceOwner,
    kind: ResourceKind,
    id: Id,
    write: bool,
) -> Result<(), StatusCode> {
    let current = authorization(state, headers, kind.storage_audience()).await?;
    if current.subject != auth.subject || current.application_id != auth.application_id {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let access = authorize_resource_action(state, &current, kind, id, write).await?;
    if &access.owner != owner {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(())
}
