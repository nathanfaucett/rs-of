use axum::{
    Json,
    extract::{Path, State},
};
use of_model::idp::contract::{
    client_registration::ClientRegistration,
    client_type::ClientType,
    error_code::ErrorCode,
    error_response::ErrorResponse,
    permission_evaluation::{IdentityAction, IdentityResource, PermissionTarget},
};

use crate::router::{
    middleware::{
        authorization::StandardAuthorization,
        identity_administration::{infrastructure_client, require_identity_permission},
    },
    state::RouterState,
};

#[utoipa::path(post, path = "/oauth2/register", request_body = ClientRegistration,
    responses((status = 200, description = "Register client", body = ClientRegistration)),
    security(("authorization" = [])))]
pub(crate) async fn register(
    State(state): State<RouterState>,
    actor: StandardAuthorization,
    Json(body): Json<ClientRegistration>,
) -> Result<Json<ClientRegistration>, ErrorResponse> {
    let reject_client_id = || {
        if body.client_id.is_some() {
            Err(ErrorResponse::new(ErrorCode::InvalidRequest))
        } else {
            Ok(())
        }
    };
    let client = if infrastructure_client(&body) {
        let application_id = state
            .oauth2_service
            .application_id_for_uri(&body.application.uri)
            .await?;
        require_identity_permission(
            &state,
            &actor,
            IdentityAction::InfrastructureClientsCreate,
            client_target(application_id, true, None),
        )
        .await?;
        reject_client_id()?;
        state
            .oauth2_service
            .register_infrastructure_client(body)
            .await?
    } else {
        require_identity_permission(
            &state,
            &actor,
            IdentityAction::ClientsRegister,
            PermissionTarget::Installation {
                resource: IdentityResource::Client { client_id: None },
            },
        )
        .await?;
        reject_client_id()?;
        let allow_application_creation = match state
            .oauth2_service
            .application_id_for_uri(&body.application.uri)
            .await
        {
            Ok(_) => false,
            Err(error) if error.error == ErrorCode::NotFound => {
                require_identity_permission(
                    &state,
                    &actor,
                    IdentityAction::ApplicationsCreate,
                    PermissionTarget::Installation {
                        resource: IdentityResource::Application { id: None },
                    },
                )
                .await?;
                true
            }
            Err(error) => return Err(error),
        };
        state
            .oauth2_service
            .register_public_client(body, allow_application_creation)
            .await?
    };
    Ok(Json(client))
}

#[utoipa::path(get, path = "/oauth2/register/{client_id}",
    params(("client_id" = String, Path)),
    responses((status = 200, description = "Get client", body = ClientRegistration)),
    security(("authorization" = [])))]
pub(crate) async fn get_register(
    State(state): State<RouterState>,
    Path(client_id): Path<String>,
    actor: StandardAuthorization,
) -> Result<Json<ClientRegistration>, ErrorResponse> {
    let client = state.oauth2_service.get_client(&client_id).await?;
    let application_id = state
        .oauth2_service
        .application_id_for_client(&client_id)
        .await?;
    let infrastructure = infrastructure_client(&client);
    let action = if infrastructure {
        IdentityAction::InfrastructureClientsRead
    } else {
        IdentityAction::ClientsRead
    };
    require_identity_permission(
        &state,
        &actor,
        action,
        client_target(application_id, infrastructure, Some(client_id)),
    )
    .await?;
    Ok(Json(client))
}

#[utoipa::path(delete, path = "/oauth2/register/{client_id}",
    params(("client_id" = String, Path)), responses((status = 200, description = "Delete client")),
    security(("authorization" = [])))]
pub(crate) async fn delete_register(
    State(state): State<RouterState>,
    Path(client_id): Path<String>,
    actor: StandardAuthorization,
) -> Result<(), ErrorResponse> {
    let client = state.oauth2_service.get_client(&client_id).await?;
    let application_id = state
        .oauth2_service
        .application_id_for_client(&client_id)
        .await?;
    let infrastructure = infrastructure_client(&client);
    let action = if infrastructure {
        IdentityAction::InfrastructureClientsDelete
    } else {
        IdentityAction::ClientsDelete
    };
    require_identity_permission(
        &state,
        &actor,
        action,
        client_target(application_id, infrastructure, Some(client_id.clone())),
    )
    .await?;
    state.oauth2_service.delete_client(&client_id).await
}

#[utoipa::path(put, path = "/oauth2/register/{client_id}",
    params(("client_id" = String, Path)), request_body = ClientRegistration,
    responses((status = 200, description = "Update client", body = ClientRegistration)),
    security(("authorization" = [])))]
pub(crate) async fn put_register(
    State(state): State<RouterState>,
    Path(client_id): Path<String>,
    actor: StandardAuthorization,
    Json(body): Json<ClientRegistration>,
) -> Result<Json<ClientRegistration>, ErrorResponse> {
    let existing = state.oauth2_service.get_client(&client_id).await?;
    let application_id = state
        .oauth2_service
        .application_id_for_client(&client_id)
        .await?;
    if body.application.uri != existing.application.uri
        || body.client_id.as_deref().is_some_and(|id| id != client_id)
    {
        return Err(ErrorResponse::new(ErrorCode::AccessDenied));
    }
    let infrastructure = infrastructure_client(&existing) || infrastructure_client(&body);
    let action = if infrastructure {
        IdentityAction::InfrastructureClientsUpdate
    } else {
        IdentityAction::ClientsUpdate
    };
    require_identity_permission(
        &state,
        &actor,
        action,
        client_target(application_id, infrastructure, Some(client_id.clone())),
    )
    .await?;
    let client = if infrastructure {
        state
            .oauth2_service
            .update_infrastructure_client(&client_id, body)
            .await?
    } else {
        state.oauth2_service.update_client(&client_id, body).await?
    };
    Ok(Json(client))
}

#[utoipa::path(post, path = "/clients/{client_id}/rotate-secret",
    params(("client_id" = String, Path)),
    responses((status = 200, description = "Rotated client secret", body = String)),
    security(("authorization" = [])))]
pub(crate) async fn rotate_client_secret(
    State(state): State<RouterState>,
    Path(client_id): Path<String>,
    actor: StandardAuthorization,
) -> Result<Json<String>, ErrorResponse> {
    let existing = state.oauth2_service.get_client(&client_id).await?;
    let application_id = state
        .oauth2_service
        .application_id_for_client(&client_id)
        .await?;
    if existing.client_type != ClientType::Confidential {
        return Err(ErrorResponse::new(ErrorCode::InvalidRequest)
            .with_description("secret rotation only supported for confidential clients"));
    }
    let infrastructure = infrastructure_client(&existing);
    let action = if infrastructure {
        IdentityAction::InfrastructureClientsUpdate
    } else {
        IdentityAction::ClientsUpdate
    };
    require_identity_permission(
        &state,
        &actor,
        action,
        client_target(application_id, infrastructure, Some(client_id.clone())),
    )
    .await?;
    let secret = state
        .oauth2_service
        .rotate_client_secret(&client_id)
        .await?;
    Ok(Json(secret))
}

pub(crate) fn client_target(
    application_id: of_model::id::Id,
    infrastructure: bool,
    client_id: Option<String>,
) -> PermissionTarget {
    let resource = IdentityResource::Client { client_id };
    if infrastructure {
        PermissionTarget::Installation { resource }
    } else {
        PermissionTarget::Application {
            application_id,
            resource,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::client_target;
    use of_model::id::Id;
    use of_model::idp::contract::permission_evaluation::IdentityAction;
    use of_model::idp::contract::permission_evaluation::PermissionEvaluationRequest;
    use of_model::idp::contract::permission_evaluation::PermissionSubject;

    #[test]
    fn infrastructure_client_creation_targets_installation_policy() {
        let mut request = PermissionEvaluationRequest {
            request_id: Id::now_v7(),
            subject: PermissionSubject::User { id: Id::now_v7() },
            action: IdentityAction::ClientsCreate,
            target: client_target(Id::now_v7(), true, None),
        };
        assert_eq!(request.policy_namespace(), Some(Id::nil()));
        request.action = IdentityAction::InfrastructureClientsCreate;
        assert_eq!(request.policy_namespace(), Some(Id::nil()));
    }
}
