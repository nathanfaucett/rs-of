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
use http::{HeaderMap, header::AUTHORIZATION, request::Parts};
use of_model::contract::principal_type::PrincipalType;
use of_model::contract::standard_claims::StandardClaims;
use of_model::id::Id;
use of_model::idp::contract::error_code::ErrorCode;
use of_model::idp::contract::error_response::ErrorResponse;

use crate::router::state::RouterState;

const AUTHORIZATION_BEARER_PREFIX: &str = "Bearer ";

/// The User that a Device access token identifies.
pub struct DeviceAuthorization {
    pub subject: Id,
}

impl DeviceAuthorization {
    /// # Errors
    /// Returns an error unless the token identifies a User and is for this API.
    pub fn from_claims(claims: &StandardClaims, audience: &str) -> Result<Self, ErrorResponse> {
        if claims.principal_type != PrincipalType::User || claims.aud != audience {
            return Err(ErrorResponse::new(ErrorCode::NotAuthorized));
        }
        let subject = claims
            .sub
            .parse()
            .map_err(|_| ErrorResponse::new(ErrorCode::NotAuthorized))?;
        Ok(Self { subject })
    }
}

impl<S> FromRequestParts<S> for DeviceAuthorization
where
    RouterState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ErrorResponse;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let state = RouterState::from_ref(state);
        let claims = validate_token(&state, &parts.headers).await?;
        Self::from_claims(&claims, &state.api_base_uri)
    }
}

/// Validates the bearer token with the IdP. The caller must check its audience and principal.
///
/// # Errors
/// Returns an error if the token is missing or rejected, or the IdP is unavailable.
pub async fn validate_token(
    state: &RouterState,
    headers: &HeaderMap,
) -> Result<StandardClaims, ErrorResponse> {
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix(AUTHORIZATION_BEARER_PREFIX))
        .ok_or_else(|| {
            ErrorResponse::new(ErrorCode::NotAuthorized)
                .with_description("missing or invalid bearer authorization header")
        })?;
    state
        .control_plane
        .validate_actor_token(token)
        .await
        .map(|(claims, _application)| claims)
        .map_err(|error| {
            ErrorResponse::new(if error == "actor token was rejected by IdP" {
                ErrorCode::NotAuthorized
            } else {
                ErrorCode::TemporarilyUnavailable
            })
        })
}

#[cfg(test)]
mod tests {
    use of_model::contract::{
        principal_type::PrincipalType, standard_claims::StandardClaims, token_type::TokenType,
        token_use::TokenUse,
    };

    use super::DeviceAuthorization;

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
            sub: "00000000-0000-0000-0000-000000000001".into(),
            principal_type: PrincipalType::User,
            resource: Some("storage".into()),
            authorization_details: None,
            scope: vec!["storage".into()],
        };
        let audience = "https://device.example";
        DeviceAuthorization::from_claims(&claims, audience)
            .err()
            .expect("rejected claims");
        claims.aud = management_service::MANAGEMENT_APPLICATION_URI.into();
        DeviceAuthorization::from_claims(&claims, audience)
            .err()
            .expect("rejected claims");
        claims.aud = audience.into();
        DeviceAuthorization::from_claims(&claims, audience)
            .ok()
            .expect("User claims for this API");
        claims.principal_type = PrincipalType::Client;
        DeviceAuthorization::from_claims(&claims, audience)
            .err()
            .expect("rejected claims");
    }
}
