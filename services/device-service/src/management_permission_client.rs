use std::{fmt, io, pin::Pin, sync::Arc};

use management_service::service::MANAGEMENT_APPLICATION_URI;
use of_management_client::apis::{
    configuration::Configuration,
    default_api::{EvaluatePermissionParams, evaluate_permission},
    support::Error,
};
use of_model::contract::{
    access_token::AccessToken, principal_type::PrincipalType, standard_claims::StandardClaims,
};
use of_model::id::Id;
use of_model::idp::contract::error_code::ErrorCode;
use of_model::idp::contract::error_response::ErrorResponse;
use of_model::idp::contract::permission_evaluation::MANAGEMENT_PERMISSION_EVALUATE_SCOPE;
use of_model::idp::contract::permission_evaluation::PermissionEvaluationRequest;
use of_model::idp::contract::permission_evaluation::PermissionEvaluationResponse;
use of_model::idp::contract::permission_evaluation::PermissionSubject;
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use server_common::http_client::{is_loopback, verification_client};

use crate::HostedControlPlane;

/// How a service asks Management for a permission decision.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ManagementPermissionConfig {
    pub api_base_uri: String,
    pub client_id: String,
    #[serde(skip_serializing)]
    pub client_secret: String,
}

impl fmt::Debug for ManagementPermissionConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ManagementPermissionConfig")
            .field("api_base_uri", &self.api_base_uri)
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

/// Issues a service bearer for the exact Management permission-evaluation audience and scope.
///
/// Implementations must authenticate the configured client and validate the returned bearer
/// before supplying its non-nil service subject for the response audit check.
pub trait PermissionTokenIssuer: Send + Sync {
    fn issue<'a>(&'a self, client_id: &'a str, client_secret: &'a str)
    -> PermissionTokenFuture<'a>;
}

pub type PermissionTokenFuture<'a> =
    Pin<Box<dyn Future<Output = Result<PermissionToken, ErrorResponse>> + Send + 'a>>;

#[allow(missing_debug_implementations, reason = "holds a credential")]
pub struct PermissionToken {
    pub access_token: AccessToken,
    pub service_subject: Id,
}

impl PermissionToken {
    /// Accepts a validated bearer only if it is this Client's evaluation token.
    ///
    /// # Errors
    ///
    /// Returns an error if the claims are for another Client, principal, audience or scope.
    pub fn from_claims(
        access_token: AccessToken,
        claims: &StandardClaims,
        client_id: &str,
    ) -> Result<Self, ErrorResponse> {
        let service_subject = claims.sub.parse::<Id>().map_err(|_err| unavailable())?;
        if claims.principal_type != PrincipalType::Client
            || claims.client_id != client_id
            || claims.aud != MANAGEMENT_APPLICATION_URI
            || claims.scope != [MANAGEMENT_PERMISSION_EVALUATE_SCOPE]
            || service_subject.is_nil()
        {
            return Err(unavailable());
        }
        Ok(Self {
            access_token,
            service_subject,
        })
    }
}

#[allow(missing_debug_implementations, reason = "holds a credential")]
#[derive(Clone)]
pub struct ManagementPermissionClient {
    base: Url,
    client_id: String,
    client_secret: String,
    client: Client,
    issuer: Arc<dyn PermissionTokenIssuer>,
}

impl ManagementPermissionClient {
    /// Validates a remote evaluator configuration before any client is built.
    ///
    /// Runtime construction rejects an invalid configuration before it touches the
    /// host credential store, so the rejection reason survives a host without one.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration is invalid (plain HTTP to another host, missing credentials, etc.).
    pub fn validate(config: &ManagementPermissionConfig) -> io::Result<()> {
        let base = Url::parse(&config.api_base_uri).map_err(|_err| invalid_configuration())?;
        if !(base.scheme() == "https" || base.scheme() == "http" && is_loopback(&base))
            || base.host().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || config.client_id.trim().is_empty()
            || config.client_secret.trim().is_empty()
        {
            return Err(invalid_configuration());
        }
        Ok(())
    }

    /// Creates a new management permission client from configuration.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration is invalid (plain HTTP to another host, missing credentials, etc.).
    pub fn new(
        config: &ManagementPermissionConfig,
        issuer: Arc<dyn PermissionTokenIssuer>,
    ) -> io::Result<Self> {
        Self::validate(config)?;
        let mut base =
            Url::parse(&config.api_base_uri).expect("configuration URL passed validation");
        base.set_path(&format!("{}/", base.path().trim_end_matches('/')));
        Ok(Self {
            base,
            client_id: config.client_id.clone(),
            client_secret: config.client_secret.clone(),
            client: verification_client()?,
            issuer,
        })
    }

    /// Evaluates a permission request against the management service.
    ///
    /// # Errors
    ///
    /// Returns an error if the request is invalid, token acquisition fails, or evaluation fails.
    #[allow(clippy::large_futures, reason = "complex async evaluation logic")]
    pub async fn evaluate(
        &self,
        request: &PermissionEvaluationRequest,
    ) -> Result<bool, ErrorResponse> {
        let PermissionSubject::User { id } = request.subject;
        if id.is_nil() || request.request_id.is_nil() || request.policy_namespace().is_none() {
            return Err(ErrorResponse::new(ErrorCode::AccessDenied));
        }
        let PermissionToken {
            access_token,
            service_subject,
        } = self
            .issuer
            .issue(&self.client_id, &self.client_secret)
            .await
            .map_err(|_err| unavailable())?;
        let configuration = Configuration {
            base_path: self.base.as_str().trim_end_matches('/').to_owned(),
            client: self.client.clone(),
            bearer_access_token: Some(access_token.0),
            ..Default::default()
        };
        let response = evaluate_permission(
            &configuration,
            EvaluatePermissionParams {
                permission_evaluation_request: serde_json::from_value(
                    serde_json::to_value(request).map_err(|_err| unavailable())?,
                )
                .map_err(|_err| unavailable())?,
            },
        )
        .await
        .map_err(|error| match error {
            Error::ResponseError(response) if matches!(response.status.as_u16(), 401 | 403) => {
                ErrorResponse::new(ErrorCode::AccessDenied)
            }
            _ => unavailable(),
        })?;
        let decision: PermissionEvaluationResponse =
            serde_json::from_value(serde_json::to_value(response).map_err(|_err| unavailable())?)
                .map_err(|_err| unavailable())?;
        if decision.request != *request
            || decision.audit.actor != request.subject
            || decision.audit.service_client_id != self.client_id
            || decision.audit.service_subject != service_subject
        {
            return Err(unavailable());
        }
        Ok(decision.allowed)
    }

    /// Replaces the HTTP client, for example to trust a deployment authority.
    #[must_use]
    pub fn with_http_client(mut self, client: Client) -> Self {
        self.client = client;
        self
    }
}

impl PermissionTokenIssuer for HostedControlPlane {
    fn issue<'a>(
        &'a self,
        client_id: &'a str,
        client_secret: &'a str,
    ) -> PermissionTokenFuture<'a> {
        Box::pin(async move {
            let token = self
                .client_credentials(
                    client_id,
                    client_secret,
                    MANAGEMENT_PERMISSION_EVALUATE_SCOPE,
                    MANAGEMENT_APPLICATION_URI,
                )
                .await
                .map_err(|_err| unavailable())?;
            let (claims, _application) = self
                .validate_actor_token(&token.access_token.0)
                .await
                .map_err(|_err| unavailable())?;
            PermissionToken::from_claims(token.access_token, &claims, client_id)
        })
    }
}

const fn unavailable() -> ErrorResponse {
    ErrorResponse::new(ErrorCode::TemporarilyUnavailable)
}

fn invalid_configuration() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "Management permission evaluation requires an HTTPS base URI without credentials, query or fragment and an evaluator Client credential",
    )
}

#[cfg(test)]
mod tests {
    use of_model::contract::{token_type::TokenType, token_use::TokenUse};

    use super::*;

    fn accepts(change: impl FnOnce(&mut StandardClaims)) -> bool {
        let mut claims = StandardClaims {
            r#type: TokenType::Bearer,
            r#use: TokenUse::Access,
            exp: 0,
            iat: 0,
            nbf: 0,
            iss: "https://idp.test".into(),
            aud: MANAGEMENT_APPLICATION_URI.into(),
            client_id: "evaluator".into(),
            sub: Id::from_u128(1).to_string(),
            principal_type: PrincipalType::Client,
            resource: None,
            authorization_details: None,
            scope: vec![MANAGEMENT_PERMISSION_EVALUATE_SCOPE.into()],
        };
        change(&mut claims);
        PermissionToken::from_claims(AccessToken("token".into()), &claims, "evaluator").is_ok()
    }

    #[test]
    fn only_the_exact_evaluation_token_is_accepted() {
        assert!(accepts(|_| {}));
        assert!(!accepts(|claims| claims.sub = "not an ID".into()));
        assert!(!accepts(|claims| claims.sub = Id::nil().to_string()));
        assert!(!accepts(|claims| claims.client_id = "other".into()));
        assert!(!accepts(|claims| claims.aud = "other".into()));
        assert!(!accepts(|claims| claims.scope.push("other".into())));
        assert!(!accepts(
            |claims| claims.principal_type = PrincipalType::User
        ));
    }
}
