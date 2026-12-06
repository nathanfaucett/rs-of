use axum::{
    Json,
    extract::{Path, Query, State},
};
use of_model::id::Id;
use of_model::idp::contract::application_registration::ApplicationRegistration;
use of_model::idp::contract::client_registration::ClientRegistration;
use of_model::idp::contract::error_code::ErrorCode;
use of_model::idp::contract::error_response::ErrorResponse;
use of_model::idp::contract::permission_evaluation::IdentityAction;
use of_model::idp::contract::permission_evaluation::IdentityResource;
use of_model::idp::contract::permission_evaluation::PermissionTarget;
use of_model::idp::contract::user_info::UserInfo;
use of_model::idp::model::application::Application;
use of_model::idp::model::key::Key;
use of_model::idp::model::oauth2_user_consent::OAuth2UserConsent;
use of_model::oauth_user::CreateUserRequest;
use of_model::oauth_user::UpdateUserInfoRequest;
use of_model::server::idp::administration::{
    Page, ResetPassword, SetUserBlockedRequest, SetUserMfaRequest,
};

use crate::router::{
    middleware::{
        authorization::StandardAuthorization,
        identity_administration::{infrastructure_client, require_identity_permission},
    },
    routes::oauth2::register::client_target,
    state::RouterState,
};

async fn require(
    state: &RouterState,
    actor: &StandardAuthorization,
    action: IdentityAction,
    resource: IdentityResource,
) -> Result<(), ErrorResponse> {
    require_identity_permission(
        state,
        actor,
        action,
        PermissionTarget::Installation { resource },
    )
    .await
}

async fn require_client_read(
    state: &RouterState,
    actor: &StandardAuthorization,
    application_id: Id,
    infrastructure: bool,
) -> Result<(), ErrorResponse> {
    let action = if infrastructure {
        IdentityAction::InfrastructureClientsRead
    } else {
        IdentityAction::ClientsRead
    };
    require_identity_permission(
        state,
        actor,
        action,
        client_target(application_id, infrastructure, None),
    )
    .await
}

async fn require_empty_client_list_read(
    state: &RouterState,
    actor: &StandardAuthorization,
    application_id: Id,
) -> Result<(), ErrorResponse> {
    match require_client_read(state, actor, application_id, false).await {
        Ok(()) => Ok(()),
        Err(error) if error.error == ErrorCode::AccessDenied => {
            require_client_read(state, actor, application_id, true).await
        }
        Err(error) => Err(error),
    }
}

#[utoipa::path(get, path = "/applications", params(Page),
    responses((status = 200, description = "Applications", body = [Application])), security(("authorization" = [])))]
pub(crate) async fn list_applications(
    State(state): State<RouterState>,
    actor: StandardAuthorization,
    Query(page): Query<Page>,
) -> Result<Json<Vec<Application>>, ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::ApplicationsRead,
        IdentityResource::Application { id: None },
    )
    .await?;
    Ok(Json(
        state
            .oauth2_service
            .list_applications(page.offset, page.limit.clamp(1, 100))
            .await?,
    ))
}

#[utoipa::path(get, path = "/applications/{application_id}/clients",
    params(("application_id" = String, Path), Page),
    responses((status = 200, description = "Application Clients", body = [ClientRegistration])),
    security(("authorization" = [])))]
pub(crate) async fn list_application_clients(
    State(state): State<RouterState>,
    Path(application_id): Path<Id>,
    actor: StandardAuthorization,
    Query(page): Query<Page>,
) -> Result<Json<Vec<ClientRegistration>>, ErrorResponse> {
    let clients = state
        .oauth2_service
        .list_application_clients(application_id, page.offset, page.limit.clamp(1, 100))
        .await?;
    if clients.is_empty() {
        require_empty_client_list_read(&state, &actor, application_id).await?;
    } else {
        for infrastructure in [false, true] {
            if clients
                .iter()
                .any(|client| infrastructure_client(client) == infrastructure)
            {
                require_client_read(&state, &actor, application_id, infrastructure).await?;
            }
        }
    }
    Ok(Json(clients))
}

#[utoipa::path(post, path = "/applications", request_body = ApplicationRegistration,
    responses((status = 200, description = "Created application", body = Application)), security(("authorization" = [])))]
pub(crate) async fn create_application(
    State(state): State<RouterState>,
    actor: StandardAuthorization,
    Json(body): Json<ApplicationRegistration>,
) -> Result<Json<Application>, ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::ApplicationsCreate,
        IdentityResource::Application { id: None },
    )
    .await?;
    Ok(Json(
        state
            .oauth2_service
            .create_application(
                body.name.unwrap_or_else(|| body.uri.clone()),
                body.uri,
                body.description,
            )
            .await?,
    ))
}

#[utoipa::path(get, path = "/applications/{application_id}", params(("application_id" = String, Path)),
    responses((status = 200, description = "Application", body = Application)), security(("authorization" = [])))]
pub(crate) async fn get_application(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: StandardAuthorization,
) -> Result<Json<Application>, ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::ApplicationsRead,
        IdentityResource::Application { id: Some(id) },
    )
    .await?;
    Ok(Json(state.oauth2_service.get_application(id).await?))
}

#[utoipa::path(put, path = "/applications/{application_id}", params(("application_id" = String, Path)),
    request_body = ApplicationRegistration, responses((status = 200, description = "Updated application", body = Application)), security(("authorization" = [])))]
pub(crate) async fn update_application(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: StandardAuthorization,
    Json(body): Json<ApplicationRegistration>,
) -> Result<Json<Application>, ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::ApplicationsUpdate,
        IdentityResource::Application { id: Some(id) },
    )
    .await?;
    let mut application = state.oauth2_service.get_application(id).await?;
    // URI is the canonical resource/audience identity, not editable profile data.
    if application.uri != body.uri {
        return Err(ErrorResponse::new(ErrorCode::AccessDenied));
    }
    if let Some(name) = body.name {
        application.name = name;
    }
    application.description = body.description;
    Ok(Json(
        state.oauth2_service.update_application(application).await?,
    ))
}

#[utoipa::path(delete, path = "/applications/{application_id}", params(("application_id" = String, Path)),
    responses((status = 200, description = "Deleted application")), security(("authorization" = [])))]
pub(crate) async fn delete_application(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: StandardAuthorization,
) -> Result<(), ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::ApplicationsDelete,
        IdentityResource::Application { id: Some(id) },
    )
    .await?;
    state.oauth2_service.delete_application(id).await
}

#[utoipa::path(get, path = "/users", params(Page),
    responses((status = 200, description = "Users", body = [UserInfo])), security(("authorization" = [])))]
pub(crate) async fn list_users(
    State(state): State<RouterState>,
    actor: StandardAuthorization,
    Query(page): Query<Page>,
) -> Result<Json<Vec<UserInfo>>, ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::UsersRead,
        IdentityResource::User { id: None },
    )
    .await?;
    Ok(Json(
        state
            .oauth2_service
            .list_user_info(page.offset, page.limit.clamp(1, 100))
            .await?,
    ))
}

#[utoipa::path(post, path = "/users", request_body = CreateUserRequest,
    responses((status = 200, description = "Created user", body = UserInfo)), security(("authorization" = [])))]
pub(crate) async fn create_user(
    State(state): State<RouterState>,
    actor: StandardAuthorization,
    Json(body): Json<CreateUserRequest>,
) -> Result<Json<UserInfo>, ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::UsersCreate,
        IdentityResource::User { id: None },
    )
    .await?;
    Ok(Json(state.oauth2_service.create_user(body).await?))
}

#[utoipa::path(get, path = "/users/{user_id}", params(("user_id" = String, Path)),
    responses((status = 200, description = "User", body = UserInfo)), security(("authorization" = [])))]
pub(crate) async fn get_user(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: StandardAuthorization,
) -> Result<Json<UserInfo>, ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::UsersRead,
        IdentityResource::User { id: Some(id) },
    )
    .await?;
    Ok(Json(state.oauth2_service.find_user_info(id).await?))
}

#[utoipa::path(put, path = "/users/{user_id}", params(("user_id" = String, Path)),
    request_body = UpdateUserInfoRequest, responses((status = 200, description = "Updated user", body = UserInfo)), security(("authorization" = [])))]
pub(crate) async fn update_user(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: StandardAuthorization,
    Json(body): Json<UpdateUserInfoRequest>,
) -> Result<Json<UserInfo>, ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::UsersUpdate,
        IdentityResource::User { id: Some(id) },
    )
    .await?;
    Ok(Json(state.oauth2_service.update_user_info(id, body).await?))
}

#[utoipa::path(delete, path = "/users/{user_id}", params(("user_id" = String, Path)),
    responses((status = 200, description = "Deleted user")), security(("authorization" = [])))]
pub(crate) async fn delete_user(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: StandardAuthorization,
) -> Result<(), ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::UsersDelete,
        IdentityResource::User { id: Some(id) },
    )
    .await?;
    state.oauth2_service.delete_user(id).await
}

#[utoipa::path(put, path = "/users/{user_id}/password", params(("user_id" = String, Path)),
    request_body = ResetPassword, responses((status = 200, description = "Reset password")), security(("authorization" = [])))]
pub(crate) async fn reset_password(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: StandardAuthorization,
    Json(body): Json<ResetPassword>,
) -> Result<(), ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::UsersResetPassword,
        IdentityResource::User { id: Some(id) },
    )
    .await?;
    state
        .oauth2_service
        .reset_user_password(id, &body.password)
        .await
}

#[utoipa::path(post, path = "/users/{user_id}/mfa", params(("user_id" = String, Path)),
    request_body = SetUserMfaRequest, responses((status = 200, description = "Updated MFA")), security(("authorization" = [])))]
pub(crate) async fn set_user_mfa(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: StandardAuthorization,
    Json(body): Json<SetUserMfaRequest>,
) -> Result<(), ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::UsersMfa,
        IdentityResource::User { id: Some(id) },
    )
    .await?;
    if body.method != "totp" && body.method != "webauthn" {
        return Err(ErrorResponse::new(ErrorCode::InvalidRequest)
            .with_description("unsupported MFA method"));
    }
    if body.method == "totp" {
        state
            .oauth2_service
            .set_user_mfa_totp_secret(id, body.enable)
            .await
    } else {
        // WebAuthn credentials would be handled separately
        state
            .oauth2_service
            .set_user_mfa_webauthn_credentials(id, None)
            .await
    }
}

#[utoipa::path(post, path = "/users/{user_id}/block", params(("user_id" = String, Path)),
    request_body = SetUserBlockedRequest, responses((status = 200, description = "Updated block status")), security(("authorization" = [])))]
pub(crate) async fn set_user_blocked(
    State(state): State<RouterState>,
    Path(id): Path<Id>,
    actor: StandardAuthorization,
    Json(body): Json<SetUserBlockedRequest>,
) -> Result<(), ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::UsersBlock,
        IdentityResource::User { id: Some(id) },
    )
    .await?;
    state
        .oauth2_service
        .set_user_blocked(id, body.blocked, None)
        .await
}

#[utoipa::path(get, path = "/users/{user_id}/consents", params(("user_id" = String, Path), Page),
    responses((status = 200, description = "Consents", body = [OAuth2UserConsent])), security(("authorization" = [])))]
pub(crate) async fn list_consents(
    State(state): State<RouterState>,
    Path(user_id): Path<Id>,
    actor: StandardAuthorization,
    Query(page): Query<Page>,
) -> Result<Json<Vec<OAuth2UserConsent>>, ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::ConsentsRead,
        IdentityResource::Consent { user_id, id: None },
    )
    .await?;
    Ok(Json(
        state
            .oauth2_service
            .list_user_consents(user_id, page.offset, page.limit.clamp(1, 100))
            .await?,
    ))
}

#[utoipa::path(delete, path = "/users/{user_id}/consents/{consent_id}",
    params(("user_id" = String, Path), ("consent_id" = String, Path)),
    responses((status = 200, description = "Revoked consent")), security(("authorization" = [])))]
pub(crate) async fn revoke_consent(
    State(state): State<RouterState>,
    Path((user_id, id)): Path<(Id, Id)>,
    actor: StandardAuthorization,
) -> Result<(), ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::ConsentsRevoke,
        IdentityResource::Consent {
            user_id,
            id: Some(id),
        },
    )
    .await?;
    state.oauth2_service.revoke_user_consent(user_id, id).await
}

#[utoipa::path(post, path = "/clients/{client_id}/keys/rotate", params(("client_id" = String, Path)),
    responses((status = 200, description = "Rotated client signing key metadata", body = Key)), security(("authorization" = [])))]
pub(crate) async fn rotate_client_key(
    State(state): State<RouterState>,
    Path(client_id): Path<String>,
    actor: StandardAuthorization,
) -> Result<Json<Key>, ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::KeysRotate,
        IdentityResource::ClientKeys {
            client_id: client_id.clone(),
        },
    )
    .await?;
    Ok(Json(
        state.oauth2_service.rotate_client_key(&client_id).await?,
    ))
}

#[utoipa::path(delete, path = "/clients/{client_id}/keys", params(("client_id" = String, Path)),
    responses((status = 200, description = "Revoked all client signing keys and local private material")), security(("authorization" = [])))]
pub(crate) async fn revoke_client_keys(
    State(state): State<RouterState>,
    Path(client_id): Path<String>,
    actor: StandardAuthorization,
) -> Result<(), ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::KeysRevoke,
        IdentityResource::ClientKeys {
            client_id: client_id.clone(),
        },
    )
    .await?;
    state.oauth2_service.revoke_client_keys(&client_id).await
}

#[utoipa::path(get, path = "/clients/{client_id}/keys", params(("client_id" = String, Path)),
    responses((status = 200, description = "Client key metadata", body = [Key])), security(("authorization" = [])))]
pub(crate) async fn list_client_keys(
    State(state): State<RouterState>,
    Path(client_id): Path<String>,
    actor: StandardAuthorization,
) -> Result<Json<Vec<Key>>, ErrorResponse> {
    require(
        &state,
        &actor,
        IdentityAction::KeysRead,
        IdentityResource::ClientKeys {
            client_id: client_id.clone(),
        },
    )
    .await?;
    Ok(Json(
        state.oauth2_service.list_client_keys(&client_id).await?,
    ))
}

#[cfg(test)]
#[path = "administration_tests.rs"]
mod tests;
