use std::io;

use management_service::service::MANAGEMENT_APPLICATION_URI;
use of_management_client::apis::{
    configuration::Configuration,
    default_api::{EvaluatePermissionParams, evaluate_permission},
    support::Error,
};
use of_model::contract::principal_type::PrincipalType;
use of_model::id::Id;
use of_model::idp::contract::client_credentials_grant_request::ClientCredentialsGrantRequest;
use of_model::idp::contract::error_code::ErrorCode;
use of_model::idp::contract::error_response::ErrorResponse;
use of_model::idp::contract::oauth2_client_auth::OAuth2ClientAuth;
use of_model::idp::contract::permission_evaluation::MANAGEMENT_PERMISSION_EVALUATE_SCOPE;
use of_model::idp::contract::permission_evaluation::PermissionEvaluationRequest;
use of_model::idp::contract::permission_evaluation::PermissionEvaluationResponse;
use of_model::idp::contract::permission_evaluation::PermissionSubject;
use of_model::idp::contract::token_endpoint_auth_method::TokenEndpointAuthMethod;
use of_model::idp::contract::token_request::TokenRequest;
use reqwest::{Client, Url};
use server_common::http_client::verification_client;

use crate::{
    config::management_permission_config::ManagementPermissionConfig, router::state::RouterState,
};

#[derive(Clone)]
pub struct ManagementPermissionClient {
    base: Url,
    client_id: String,
    client_secret: String,
    client: Client,
}

impl ManagementPermissionClient {
    /// Validates a remote evaluator configuration before any client is built.
    ///
    /// Runtime construction rejects an invalid configuration before it touches the
    /// host credential store, so the rejection reason survives a host without one.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration is invalid (non-HTTPS URI, missing credentials, etc.).
    pub fn validate(config: &ManagementPermissionConfig) -> io::Result<()> {
        let base = Url::parse(&config.api_base_uri).map_err(|_err| invalid_configuration())?;
        if base.scheme() != "https"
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
    /// Returns an error if the configuration is invalid (non-HTTPS URI, missing credentials, etc.).
    pub fn new(config: &ManagementPermissionConfig) -> io::Result<Self> {
        Self::validate(config)?;
        let mut base =
            Url::parse(&config.api_base_uri).expect("configuration URL passed validation");
        base.set_path(&format!("{}/", base.path().trim_end_matches('/')));
        Ok(Self {
            base,
            client_id: config.client_id.clone(),
            client_secret: config.client_secret.clone(),
            client: verification_client()?,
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
        state: &RouterState,
        request: &PermissionEvaluationRequest,
    ) -> Result<bool, ErrorResponse> {
        let PermissionSubject::User { id } = request.subject;
        if id.is_nil() || request.request_id.is_nil() || request.policy_namespace().is_none() {
            return Err(ErrorResponse::new(ErrorCode::AccessDenied));
        }
        let token = state
            .oauth2_service
            .token(
                TokenRequest::ClientCredentials(ClientCredentialsGrantRequest {
                    client_id: self.client_id.clone(),
                    client_secret: self.client_secret.clone(),
                    scope: Some(MANAGEMENT_PERMISSION_EVALUATE_SCOPE.into()),
                    audience: Some(MANAGEMENT_APPLICATION_URI.into()),
                    resource: None,
                }),
                Some(OAuth2ClientAuth {
                    client_id: self.client_id.clone(),
                    client_secret: Some(self.client_secret.clone()),
                    method: TokenEndpointAuthMethod::ClientSecretBasic,
                }),
            )
            .await
            .map_err(|_err| unavailable())?;
        let claims = state
            .oauth2_service
            .validate_access_token(&token.access_token.0, MANAGEMENT_APPLICATION_URI)
            .await
            .map_err(|_err| unavailable())?;
        let service_subject = claims.sub.parse::<Id>().map_err(|_err| unavailable())?;
        if claims.principal_type != PrincipalType::Client
            || claims.client_id != self.client_id
            || claims.scope != [MANAGEMENT_PERMISSION_EVALUATE_SCOPE]
            || service_subject.is_nil()
        {
            return Err(unavailable());
        }
        let configuration = Configuration {
            base_path: self.base.as_str().trim_end_matches('/').to_owned(),
            client: self.client.clone(),
            bearer_access_token: Some(token.access_token.0),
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

    #[cfg(test)]
    pub(crate) fn with_test_root(mut self, pem: &[u8]) -> io::Result<Self> {
        self.client = Client::builder()
            .use_rustls_tls()
            .tls_built_in_root_certs(false)
            .add_root_certificate(reqwest::Certificate::from_pem(pem).map_err(io::Error::other)?)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(std::time::Duration::from_secs(1))
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .map_err(io::Error::other)?;
        Ok(self)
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
