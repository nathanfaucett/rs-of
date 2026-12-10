#![allow(
    clippy::map_err_ignore,
    reason = "error conversion without original error preservation"
)]
#![allow(
    clippy::absolute_paths,
    reason = "fully qualified paths in device authorization"
)]
#![allow(clippy::uninlined_format_args, reason = "simple error formatting")]
#![allow(clippy::missing_const_for_fn, reason = "constructor for convenience")]
use axum::extract::{FromRef, FromRequestParts};
use http::{HeaderValue, header::AUTHORIZATION, request::Parts};
use of_model::contract::standard_claims::StandardClaims;
use of_model::id::Id;
use of_model::idp::contract::error_code::ErrorCode;
use of_model::idp::contract::error_response::ErrorResponse;

use crate::router::state::RouterState;

pub const AUTHORIZATION_BEARER_PREFIX: &str = "Bearer ";

pub struct DeviceAuthorization {
    pub subject: Id,
    #[allow(dead_code, reason = "reserved for future authorization scope")]
    pub(crate) application_id: Id,
}

impl DeviceAuthorization {
    pub fn new(subject: Id, application_id: Id) -> Self {
        Self {
            subject,
            application_id,
        }
    }
}

impl<S> FromRequestParts<S> for DeviceAuthorization
where
    RouterState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ErrorResponse;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        if let Some(authorization_header_value) = parts.headers.get(AUTHORIZATION) {
            let authorization_string = authorization_from_header(authorization_header_value)?;
            let router_state = RouterState::from_ref(state);
            let (claims, application_id) = router_state
                .control_plane
                .validate_actor_token(authorization_string)
                .await
                .map_err(|error| {
                    if error == "actor token was rejected by IdP" {
                        ErrorResponse::new(ErrorCode::NotAuthorized)
                    } else {
                        ErrorResponse::new(ErrorCode::TemporarilyUnavailable)
                    }
                })?;
            if !device_audience(&claims, &router_state.api_base_uri) {
                return Err(ErrorResponse::new(ErrorCode::NotAuthorized));
            }
            let subject = claims
                .sub
                .parse::<Id>()
                .map_err(|_| ErrorResponse::new(ErrorCode::NotAuthorized))?;
            return Ok(Self::new(subject, application_id));
        }

        Err(ErrorResponse::new(ErrorCode::NotAuthorized)
            .with_description("missing authorization header"))
    }
}

fn device_audience(claims: &StandardClaims, audience: &str) -> bool {
    claims.principal_type == of_model::contract::principal_type::PrincipalType::User
        && claims.aud == audience
}

fn authorization_from_header(
    authorization_header_value: &HeaderValue,
) -> Result<&str, ErrorResponse> {
    log::debug!("parsing authorization header");
    match authorization_header_value.to_str() {
        Ok(authorization_string) => {
            if authorization_string.len() < AUTHORIZATION_BEARER_PREFIX.len() {
                log::warn!(
                    "invalid authorization header is too short: length={}",
                    authorization_string.len()
                );
                return Err(ErrorResponse::new(ErrorCode::NotAuthorized)
                    .with_description("authorization header is too short"));
            }
            if !authorization_string.starts_with(AUTHORIZATION_BEARER_PREFIX) {
                log::warn!(
                    "authorization header does not start with 'Bearer ', starts with: {}",
                    authorization_string.chars().take(10).collect::<String>()
                );
                return Err(ErrorResponse::new(ErrorCode::NotAuthorized)
                    .with_description("authorization header does not start with 'Bearer '"));
            }
            log::debug!("authorization header parsed successfully");
            Ok(&authorization_string[AUTHORIZATION_BEARER_PREFIX.len()..])
        }
        Err(e) => {
            log::warn!(
                "invalid authorization header cannot be parsed as string: {}",
                e
            );
            Err(ErrorResponse::new(ErrorCode::NotAuthorized)
                .with_description("invalid authorization header cannot be parsed as string"))
        }
    }
}

#[cfg(test)]
mod tests {
    use of_model::contract::{
        principal_type::PrincipalType, standard_claims::StandardClaims, token_type::TokenType,
        token_use::TokenUse,
    };

    use super::device_audience;

    #[test]
    fn only_user_principals_with_device_audience_are_accepted() {
        let mut claims = StandardClaims {
            r#type: TokenType::Bearer,
            r#use: TokenUse::Access,
            exp: i64::MAX,
            iat: 0,
            nbf: 0,
            iss: "issuer".into(),
            aud: "storage".into(),
            client_id: "client".into(),
            sub: "owner".into(),
            principal_type: PrincipalType::User,
            resource: Some("storage".into()),
            authorization_details: None,
            scope: vec!["storage".into()],
        };
        let audience = "https://device.example";
        assert!(!device_audience(&claims, audience));
        claims.aud = management_service::MANAGEMENT_APPLICATION_URI.into();
        assert!(!device_audience(&claims, audience));
        claims.aud = audience.into();
        assert!(device_audience(&claims, audience));
        claims.principal_type = PrincipalType::Client;
        assert!(!device_audience(&claims, audience));
    }
}
