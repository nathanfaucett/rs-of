use std::sync::Arc;

use idp_service::{
    oauth2::service::OAuth2Service,
    ofdb::{
        DbApplicationRepo, DbClientRepo, DbKeyRepo, DbOAuth2AuthorizationCodeRepo,
        DbOAuth2RefreshTokenRepo, DbOAuth2UserConsentRepo, DbUserRepo,
    },
    repo::EncryptedKeys,
};
use management_service::service::MANAGEMENT_APPLICATION_URI;
use of_model::contract::principal_type::PrincipalType;
use of_model::id::Id;
use of_model::idp::contract::client_credentials_grant_request::ClientCredentialsGrantRequest;
use of_model::idp::contract::error_code::ErrorCode;
use of_model::idp::contract::error_response::ErrorResponse;
use of_model::idp::contract::oauth2_client_auth::OAuth2ClientAuth;
use of_model::idp::contract::permission_evaluation::MANAGEMENT_PERMISSION_EVALUATE_SCOPE;
use of_model::idp::contract::token_endpoint_auth_method::TokenEndpointAuthMethod;
use of_model::idp::contract::token_request::TokenRequest;

use device_service::{PermissionToken, PermissionTokenFuture, PermissionTokenIssuer};

pub type NativeOAuth2Service = OAuth2Service<
    DbApplicationRepo,
    DbClientRepo,
    DbOAuth2AuthorizationCodeRepo,
    DbOAuth2RefreshTokenRepo,
    DbUserRepo,
    DbOAuth2UserConsentRepo,
    DbKeyRepo,
    EncryptedKeys,
>;

/// Issues evaluation tokens in this process, because the `IdP` is its own issuer.
pub struct LocalTokenIssuer(pub Arc<NativeOAuth2Service>);

impl PermissionTokenIssuer for LocalTokenIssuer {
    fn issue<'a>(
        &'a self,
        client_id: &'a str,
        client_secret: &'a str,
    ) -> PermissionTokenFuture<'a> {
        Box::pin(async move {
            let token = self
                .0
                .token(
                    TokenRequest::ClientCredentials(ClientCredentialsGrantRequest {
                        client_id: client_id.into(),
                        client_secret: client_secret.into(),
                        scope: Some(MANAGEMENT_PERMISSION_EVALUATE_SCOPE.into()),
                        audience: Some(MANAGEMENT_APPLICATION_URI.into()),
                        resource: None,
                    }),
                    Some(OAuth2ClientAuth {
                        client_id: client_id.into(),
                        client_secret: Some(client_secret.into()),
                        method: TokenEndpointAuthMethod::ClientSecretBasic,
                    }),
                )
                .await
                .map_err(|_err| unavailable())?;
            let claims = self
                .0
                .validate_access_token(&token.access_token.0, MANAGEMENT_APPLICATION_URI)
                .await
                .map_err(|_err| unavailable())?;
            let service_subject = claims.sub.parse::<Id>().map_err(|_err| unavailable())?;
            if claims.principal_type != PrincipalType::Client
                || claims.client_id != client_id
                || claims.scope != [MANAGEMENT_PERMISSION_EVALUATE_SCOPE]
                || service_subject.is_nil()
            {
                return Err(unavailable());
            }
            Ok(PermissionToken {
                access_token: token.access_token,
                service_subject,
            })
        })
    }
}

const fn unavailable() -> ErrorResponse {
    ErrorResponse::new(ErrorCode::TemporarilyUnavailable)
}
