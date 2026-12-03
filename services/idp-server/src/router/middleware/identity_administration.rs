use of_model::contract::principal_type::PrincipalType;
use of_model::id::Id;
use of_model::idp::contract::client_registration::ClientRegistration;
use of_model::idp::contract::error_code::ErrorCode;
use of_model::idp::contract::error_response::ErrorResponse;
use of_model::idp::contract::grant_type::GrantType;
use of_model::idp::contract::permission_evaluation::PermissionEvaluationRequest;
use of_model::idp::contract::permission_evaluation::PermissionSubject;
use of_model::idp::contract::permission_evaluation::PermissionTarget;
use of_model::idp::contract::permission_evaluation::{
    IdentityAction, MANAGEMENT_POLICY_ADMINISTRATION_SCOPE, MANAGEMENT_UI_APPLICATION_URI,
};

use crate::router::{middleware::authorization::StandardAuthorization, state::RouterState};

pub(crate) async fn require_identity_permission(
    state: &RouterState,
    actor: &StandardAuthorization,
    action: IdentityAction,
    target: PermissionTarget,
) -> Result<(), ErrorResponse> {
    require_identity_permission_for_audience(state, actor, &state.service_audience, action, target)
        .await
}

pub(crate) async fn require_identity_permission_for_audience(
    state: &RouterState,
    actor: &StandardAuthorization,
    audience: &str,
    action: IdentityAction,
    target: PermissionTarget,
) -> Result<(), ErrorResponse> {
    if actor.claims.principal_type != PrincipalType::User || actor.claims.aud != audience {
        return Err(ErrorResponse::new(ErrorCode::AccessDenied));
    }
    let target = match target {
        PermissionTarget::Application { application_id, .. } if application_id.is_nil() => {
            return Err(ErrorResponse::new(ErrorCode::AccessDenied));
        }
        PermissionTarget::Application {
            application_id,
            resource,
        } if actor.application_id != application_id => {
            match state
                .oauth2_service
                .application_id_for_uri(MANAGEMENT_UI_APPLICATION_URI)
                .await
            {
                Ok(management) if management == actor.application_id => {
                    PermissionTarget::Installation { resource }
                }
                Ok(_) => return Err(ErrorResponse::new(ErrorCode::AccessDenied)),
                Err(error) if error.error == ErrorCode::NotFound => {
                    return Err(ErrorResponse::new(ErrorCode::AccessDenied));
                }
                Err(error) => return Err(error),
            }
        }
        target => target,
    };
    let request = PermissionEvaluationRequest {
        request_id: Id::now_v7(),
        subject: PermissionSubject::User { id: actor.subject },
        action,
        target,
    };
    let allowed = if let Some(local) = state.local_permissions.as_ref() {
        local
            .evaluate(&request)
            .await
            .map_err(|_| ErrorResponse::new(ErrorCode::TemporarilyUnavailable))?
    } else if let Some(remote) = state.management_permissions.as_ref() {
        remote.evaluate(state, &request).await?
    } else {
        return Err(ErrorResponse::new(ErrorCode::AccessDenied)
            .with_description("Management permission evaluation is not configured"));
    };
    if !allowed {
        return Err(ErrorResponse::new(ErrorCode::AccessDenied));
    }
    Ok(())
}

pub(crate) fn infrastructure_client(client: &ClientRegistration) -> bool {
    client.allowed_grant_types.is_empty()
        || client
            .allowed_grant_types
            .contains(&GrantType::ClientCredentials)
        || client.allowed_scopes.iter().any(|scope| {
            scope != MANAGEMENT_POLICY_ADMINISTRATION_SCOPE
                && (scope.starts_with("idp.") || scope.starts_with("management."))
        })
}
