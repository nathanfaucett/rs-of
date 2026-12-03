use axum::{
    Json,
    extract::{Path, Query, State},
};
use management_service::service::{ROLES_READ_PERMISSION, ROLES_WRITE_PERMISSION};
use of_model::idp::contract::{error_code::ErrorCode, error_response::ErrorResponse};
use of_model::server::management::roles::{CreateRoleRequest, ListRolesQuery, RoleResponse};

use crate::router::{
    middleware::management_authorization::ManagementAuthorization,
    state::{ManagementRouterService, RouterState},
};

#[cfg(test)]
#[path = "permission_boundary_tests.rs"]
mod permission_boundary_tests;

#[utoipa::path(
    get,
    path = "/applications/{application_id}/roles",
    params(
        ("application_id" = String, Path, description = "Application ID"),
        ListRolesQuery
    ),
    responses((status = 200, description = "List roles", body = [RoleResponse])),
    security(
        ("authorization" = [])
    )
)]
pub(crate) async fn list_roles(
    State(state): State<RouterState>,
    Path(application_id): Path<of_model::id::Id>,
    Query(query): Query<ListRolesQuery>,
    authorization: ManagementAuthorization,
) -> Result<Json<Vec<RoleResponse>>, ErrorResponse> {
    require_application_permission(
        state.management_service.as_ref(),
        &authorization,
        application_id,
        ROLES_READ_PERMISSION,
    )
    .await?;

    let roles = state
        .management_service
        .list_roles(application_id, query.offset, normalize_limit(query.limit))
        .await
        .map_err(ErrorResponse::from)?;

    Ok(Json(roles.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    post,
    path = "/applications/{application_id}/roles",
    params(
        ("application_id" = String, Path, description = "Application ID")
    ),
    request_body = CreateRoleRequest,
    responses((status = 201, description = "Create role", body = RoleResponse)),
    security(
        ("authorization" = [])
    )
)]
pub(crate) async fn create_role(
    State(state): State<RouterState>,
    Path(application_id): Path<of_model::id::Id>,
    authorization: ManagementAuthorization,
    Json(body): Json<CreateRoleRequest>,
) -> Result<Json<RoleResponse>, ErrorResponse> {
    require_application_permission(
        state.management_service.as_ref(),
        &authorization,
        application_id,
        ROLES_WRITE_PERMISSION,
    )
    .await?;

    let role = state
        .management_service
        .create_role(application_id, &body.name, body.description.as_deref())
        .await
        .map_err(ErrorResponse::from)?;

    Ok(Json(role.into()))
}

#[utoipa::path(
    put,
    path = "/applications/{application_id}/roles/{role_id}",
    params(
        ("application_id" = String, Path, description = "Application ID"),
        ("role_id" = String, Path, description = "Role ID")
    ),
    request_body = CreateRoleRequest,
    responses((status = 200, description = "Update role", body = RoleResponse)),
    security(
        ("authorization" = [])
    )
)]
pub(crate) async fn update_role(
    State(state): State<RouterState>,
    Path((application_id, role_id)): Path<(of_model::id::Id, of_model::id::Id)>,
    authorization: ManagementAuthorization,
    Json(body): Json<CreateRoleRequest>,
) -> Result<Json<RoleResponse>, ErrorResponse> {
    require_application_permission(
        state.management_service.as_ref(),
        &authorization,
        application_id,
        ROLES_WRITE_PERMISSION,
    )
    .await?;

    let Some(mut role) = state
        .management_service
        .find_role_by_id(application_id, role_id)
        .await
        .map_err(ErrorResponse::from)?
    else {
        return Err(ErrorResponse::new(ErrorCode::NotFound).with_description("Role not found"));
    };
    role.name = body.name;
    role.description = body.description;

    let role = state
        .management_service
        .update_role(role)
        .await
        .map_err(ErrorResponse::from)?;

    Ok(Json(role.into()))
}

#[utoipa::path(
    delete,
    path = "/applications/{application_id}/roles/{role_id}",
    params(
        ("application_id" = String, Path, description = "Application ID"),
        ("role_id" = String, Path, description = "Role ID")
    ),
    responses((status = 204, description = "Delete role")),
    security(
        ("authorization" = [])
    )
)]
pub(crate) async fn delete_role(
    State(state): State<RouterState>,
    Path((application_id, role_id)): Path<(of_model::id::Id, of_model::id::Id)>,
    authorization: ManagementAuthorization,
) -> Result<(), ErrorResponse> {
    require_application_permission(
        state.management_service.as_ref(),
        &authorization,
        application_id,
        ROLES_WRITE_PERMISSION,
    )
    .await?;

    if state
        .management_service
        .find_role_by_id(application_id, role_id)
        .await
        .map_err(ErrorResponse::from)?
        .is_none()
    {
        return Err(ErrorResponse::new(ErrorCode::NotFound).with_description("Role not found"));
    }

    state
        .management_service
        .delete_role_by_id(application_id, role_id)
        .await
        .map_err(ErrorResponse::from)
}

#[utoipa::path(
    get,
    path = "/applications/{application_id}/users/{user_id}/roles",
    params(
        ("application_id" = String, Path, description = "Application ID"),
        ("user_id" = String, Path, description = "User ID")
    ),
    responses((status = 200, description = "List user roles", body = [RoleResponse])),
    security(
        ("authorization" = [])
    )
)]
pub(crate) async fn list_user_roles(
    State(state): State<RouterState>,
    Path((application_id, user_id)): Path<(of_model::id::Id, of_model::id::Id)>,
    authorization: ManagementAuthorization,
) -> Result<Json<Vec<RoleResponse>>, ErrorResponse> {
    require_application_permission(
        state.management_service.as_ref(),
        &authorization,
        application_id,
        ROLES_READ_PERMISSION,
    )
    .await?;

    let roles = state
        .management_service
        .list_user_roles(application_id, user_id)
        .await
        .map_err(ErrorResponse::from)?;

    Ok(Json(roles.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    post,
    path = "/applications/{application_id}/users/{user_id}/roles/{role_id}",
    params(
        ("application_id" = String, Path, description = "Application ID"),
        ("user_id" = String, Path, description = "User ID"),
        ("role_id" = String, Path, description = "Role ID")
    ),
    responses((status = 204, description = "Assign role to user")),
    security(
        ("authorization" = [])
    )
)]
pub(crate) async fn assign_role_to_user(
    State(state): State<RouterState>,
    Path((application_id, user_id, role_id)): Path<(
        of_model::id::Id,
        of_model::id::Id,
        of_model::id::Id,
    )>,
    authorization: ManagementAuthorization,
) -> Result<(), ErrorResponse> {
    require_application_permission(
        state.management_service.as_ref(),
        &authorization,
        application_id,
        ROLES_WRITE_PERMISSION,
    )
    .await?;

    if state
        .management_service
        .find_role_by_id(application_id, role_id)
        .await
        .map_err(ErrorResponse::from)?
        .is_none()
    {
        return Err(ErrorResponse::new(ErrorCode::NotFound).with_description("Role not found"));
    }

    state
        .management_service
        .add_role_to_user(application_id, user_id, role_id)
        .await
        .map_err(ErrorResponse::from)
}

#[utoipa::path(
    delete,
    path = "/applications/{application_id}/users/{user_id}/roles/{role_id}",
    params(
        ("application_id" = String, Path, description = "Application ID"),
        ("user_id" = String, Path, description = "User ID"),
        ("role_id" = String, Path, description = "Role ID")
    ),
    responses((status = 204, description = "Revoke role from user")),
    security(
        ("authorization" = [])
    )
)]
pub(crate) async fn revoke_role_from_user(
    State(state): State<RouterState>,
    Path((application_id, user_id, role_id)): Path<(
        of_model::id::Id,
        of_model::id::Id,
        of_model::id::Id,
    )>,
    authorization: ManagementAuthorization,
) -> Result<(), ErrorResponse> {
    require_application_permission(
        state.management_service.as_ref(),
        &authorization,
        application_id,
        ROLES_WRITE_PERMISSION,
    )
    .await?;

    state
        .management_service
        .remove_role_from_user(application_id, user_id, role_id)
        .await
        .map_err(ErrorResponse::from)
}

pub(crate) async fn require_application_permission(
    management_service: &ManagementRouterService,
    authorization: &ManagementAuthorization,
    application_id: of_model::id::Id,
    permission: &str,
) -> Result<(), ErrorResponse> {
    if !application_id.is_nil() {
        if authorization.application_id == application_id
            && application_id
                != management_service
                    .installation_policy_application()
                    .await
                    .map_err(ErrorResponse::from)?
            && management_service
                .has_user_application_permission(authorization.subject, application_id, permission)
                .await
                .map_err(ErrorResponse::from)?
        {
            return Ok(());
        }
        if authorization.installation_policy_scope
            && management_service
                .has_installation_policy_permission(authorization.subject, permission)
                .await
                .map_err(ErrorResponse::from)?
        {
            return Ok(());
        }
    }
    Err(ErrorResponse::new(ErrorCode::AccessDenied)
        .with_description("missing required policy permission"))
}

fn normalize_limit(limit: u32) -> u32 {
    limit.clamp(1, 100)
}
