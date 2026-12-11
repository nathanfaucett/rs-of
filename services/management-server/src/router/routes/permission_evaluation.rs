use axum::{
    Json,
    extract::State,
    http::{HeaderMap, header::AUTHORIZATION},
};
use management_service::service::MANAGEMENT_APPLICATION_URI;
use of_model::contract::{principal_type::PrincipalType, standard_claims::StandardClaims};
use of_model::id::Id;
use of_model::idp::contract::error_code::ErrorCode;
use of_model::idp::contract::error_response::ErrorResponse;
use of_model::idp::contract::permission_evaluation::MANAGEMENT_PERMISSION_EVALUATE_SCOPE;
use of_model::idp::contract::permission_evaluation::PermissionAuditIdentity;
use of_model::idp::contract::permission_evaluation::PermissionEvaluationRequest;
use of_model::idp::contract::permission_evaluation::PermissionEvaluationResponse;
use of_model::idp::contract::permission_evaluation::PermissionSubject;
use of_model::idp::contract::permission_evaluation::PermissionTarget;

use crate::router::state::RouterState;

#[utoipa::path(
    post, path = "/permissions/evaluate",
    request_body = PermissionEvaluationRequest,
    responses(
        (status = 200, description = "Exact permission decision", body = PermissionEvaluationResponse),
        (status = 401, description = "Invalid caller"),
        (status = 403, description = "Caller cannot assert this actor or scope"),
        (status = 503, description = "Identity or policy authority unavailable")
    ),
    security(("authorization" = []))
)]
pub async fn evaluate_permission(
    State(state): State<RouterState>,
    headers: HeaderMap,
    Json(request): Json<PermissionEvaluationRequest>,
) -> Result<Json<PermissionEvaluationResponse>, ErrorResponse> {
    let bearer = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ErrorResponse::new(ErrorCode::NotAuthorized))?;
    let (claims, caller_application) = state
        .control_plane
        .validate_actor_token(bearer)
        .await
        .map_err(|error| {
            ErrorResponse::new(if error == "actor token was rejected by IdP" {
                ErrorCode::NotAuthorized
            } else {
                ErrorCode::TemporarilyUnavailable
            })
        })?;
    let audit = bind_actor(
        &claims,
        caller_application,
        state.control_plane.permission_evaluator_client_id(),
        &request,
    )?;

    let PermissionSubject::User { id } = request.subject;
    let allowed = state
        .management_service
        .evaluate_permission(&request)
        .await
        .map_err(|_err| ErrorResponse::new(ErrorCode::TemporarilyUnavailable))?;
    log::info!(
        "permission decision: request={} caller={} client={} actor={} action={} target={:?} allowed={}",
        request.request_id,
        audit.service_subject,
        audit.service_client_id,
        id,
        request.action.permission(),
        request.target,
        allowed
    );
    Ok(Json(PermissionEvaluationResponse {
        request,
        audit,
        allowed,
    }))
}

fn bind_actor(
    claims: &StandardClaims,
    caller_application: Id,
    evaluator_client_id: Option<&str>,
    request: &PermissionEvaluationRequest,
) -> Result<PermissionAuditIdentity, ErrorResponse> {
    let caller = claims.sub.parse::<Id>().map_err(|_err| denied())?;
    let PermissionSubject::User { id } = request.subject;
    if caller.is_nil()
        || id.is_nil()
        || request.request_id.is_nil()
        || claims.aud != MANAGEMENT_APPLICATION_URI
        || request.policy_namespace().is_none()
    {
        return Err(denied());
    }
    match claims.principal_type {
        PrincipalType::Client => {
            if evaluator_client_id != Some(claims.client_id.as_str())
                || claims.scope.len() != 1
                || claims.scope[0] != MANAGEMENT_PERMISSION_EVALUATE_SCOPE
            {
                return Err(denied());
            }
        }
        PrincipalType::User => {
            let in_caller_application = matches!(&request.target,
                PermissionTarget::Application { application_id, .. } if *application_id == caller_application);
            if caller != id || !in_caller_application {
                return Err(denied());
            }
        }
    }
    Ok(PermissionAuditIdentity {
        service_subject: caller,
        service_client_id: claims.client_id.clone(),
        actor: request.subject.clone(),
    })
}

const fn denied() -> ErrorResponse {
    ErrorResponse::new(ErrorCode::AccessDenied)
}

#[cfg(test)]
mod tests {
    use super::bind_actor;
    use management_service::service::MANAGEMENT_APPLICATION_URI;
    use of_model::contract::{
        principal_type::PrincipalType, standard_claims::StandardClaims, token_type::TokenType,
        token_use::TokenUse,
    };
    use of_model::id::Id;
    use of_model::idp::contract::permission_evaluation::IdentityAction;
    use of_model::idp::contract::permission_evaluation::IdentityResource;
    use of_model::idp::contract::permission_evaluation::MANAGEMENT_PERMISSION_EVALUATE_SCOPE;
    use of_model::idp::contract::permission_evaluation::PermissionEvaluationRequest;
    use of_model::idp::contract::permission_evaluation::PermissionSubject;
    use of_model::idp::contract::permission_evaluation::PermissionTarget;

    #[test]
    fn actor_binding_requires_the_distinct_idp_relationship_or_the_same_user() {
        let app = Id::now_v7();
        let actor = Id::now_v7();
        let mut request = PermissionEvaluationRequest {
            request_id: Id::now_v7(),
            subject: PermissionSubject::User { id: actor },
            action: IdentityAction::ClientsRead,
            target: PermissionTarget::Application {
                application_id: app,
                resource: IdentityResource::Client {
                    client_id: Some("client".into()),
                },
            },
        };
        let mut claims = StandardClaims {
            r#type: TokenType::Bearer,
            r#use: TokenUse::Access,
            exp: i64::MAX,
            iat: 0,
            nbf: 0,
            iss: "issuer".into(),
            aud: MANAGEMENT_APPLICATION_URI.into(),
            client_id: "idp-evaluator".into(),
            sub: Id::now_v7().to_string(),
            principal_type: PrincipalType::Client,
            resource: None,
            authorization_details: None,
            scope: vec![MANAGEMENT_PERMISSION_EVALUATE_SCOPE.into()],
        };
        bind_actor(&claims, app, None, &request).unwrap_err();
        bind_actor(&claims, app, Some("storage-client"), &request).unwrap_err();
        bind_actor(&claims, app, Some("idp-evaluator"), &request).unwrap();
        claims.principal_type = PrincipalType::User;
        bind_actor(&claims, app, Some("idp-evaluator"), &request).unwrap_err();
        claims.sub = actor.to_string();
        bind_actor(&claims, app, None, &request).unwrap();
        bind_actor(&claims, Id::now_v7(), None, &request).unwrap_err();
        request.target = PermissionTarget::Installation {
            resource: IdentityResource::Client {
                client_id: Some("client".into()),
            },
        };
        bind_actor(&claims, app, None, &request).unwrap_err();
    }
}
