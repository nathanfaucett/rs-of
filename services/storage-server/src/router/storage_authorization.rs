use std::sync::Arc;

use axum::{Router, http::StatusCode};
use data_node::resources::{Resources, api::Files};
use of_model::contract::{
    authorization_details::{AuthorizationDetail, StorageAuthorizationAction},
    principal_type::PrincipalType,
    token_type::TokenType,
    token_use::TokenUse,
};
use of_model::idp::contract::introspection_response::IntrospectionResponse;

use crate::{
    idp_client::{IdpClient, IdpIntrospectionError},
    router::{
        resource_access::resolve_resource_access,
        storage_socket::{
            StorageSocketAccess, StorageSocketAuthorizationError, StorageSocketAuthorizer,
            storage_router,
        },
    },
};
use file_system::resource::FileSystemId;
use of_model::{
    id::Id,
    storage::{
        contract::{
            request::StorageRequest,
            response::{StorageErrorCode, StorageResponse},
        },
        resource_catalog::ResourceKind,
        session::StorageSession,
    },
};
use storage_service::ResourceOwner;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageAuthorizationError {
    InvalidToken,
    ServiceUnavailable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StorageAuthorization {
    pub subject: String,
    pub application_id: String,
    pub resource: String,
    pub expires_at: i64,
    pub can_read: bool,
    pub can_write: bool,
}

impl StorageAuthorization {
    #[must_use]
    pub fn is_current(&self) -> bool {
        self.expires_at > unix_time_seconds()
    }
}

pub async fn authorize_storage_token(
    idp_client: &IdpClient,
    token: &str,
) -> Result<StorageAuthorization, StorageAuthorizationError> {
    authorize_inspected_token(idp_client.introspect(token).await)
}

pub async fn inspect_storage_token_read_only(
    idp_client: &IdpClient,
    token: &str,
    renew: bool,
) -> Result<StorageAuthorization, StorageAuthorizationError> {
    authorize_inspected_token(if renew {
        idp_client.inspect_identity(token).await
    } else {
        idp_client.inspect_identity_read_only(token).await
    })
}

pub fn authorize_inspected_token(
    response: Result<IntrospectionResponse, IdpIntrospectionError>,
) -> Result<StorageAuthorization, StorageAuthorizationError> {
    let response = response.map_err(|error| match error {
        IdpIntrospectionError::InvalidToken => StorageAuthorizationError::InvalidToken,
        IdpIntrospectionError::ServiceUnavailable => StorageAuthorizationError::ServiceUnavailable,
    })?;
    storage_authorization(response)
}

pub fn scoped_file_system_socket_router(idp_client: IdpClient, resources: Resources) -> Router {
    storage_router(Arc::new(scoped_file_system_socket_authorizer(
        idp_client, resources,
    )))
}

pub const fn scoped_file_system_socket_authorizer(
    idp_client: IdpClient,
    resources: Resources,
) -> impl StorageSocketAuthorizer {
    ScopedFileSystemSocketAuthorizer {
        idp_client,
        resources,
    }
}

struct ScopedFileSystemSocketAuthorizer {
    idp_client: IdpClient,
    resources: Resources,
}

/// The files of one authorized Resource on the Node.
struct ResourceFiles {
    resources: Resources,
    owner: ResourceOwner,
    id: Id,
}

impl StorageSession for ResourceFiles {
    async fn execute_session(&self, request: StorageRequest) -> StorageResponse {
        let files = Files {
            owner: self.owner.clone(),
            id: self.id,
            request,
        };
        self.resources.call(files).await.unwrap_or_else(|error| {
            log::warn!("Storage file operation failed: {error}");
            StorageResponse::Error {
                code: StorageErrorCode::OperationFailed,
            }
        })
    }
}

impl StorageSocketAuthorizer for ScopedFileSystemSocketAuthorizer {
    type Session = ResourceFiles;

    async fn authorize(
        &self,
        token: String,
        resource_id: String,
    ) -> Result<StorageSocketAccess<Self::Session>, StorageSocketAuthorizationError> {
        let resource_id = FileSystemId::parse(&resource_id)
            .map_err(|_| StorageSocketAuthorizationError::InvalidToken)?;
        let authorization = authorize_storage_token(&self.idp_client, &token)
            .await
            .map_err(|error| match error {
                StorageAuthorizationError::InvalidToken => {
                    StorageSocketAuthorizationError::InvalidToken
                }
                StorageAuthorizationError::ServiceUnavailable => {
                    StorageSocketAuthorizationError::ServiceUnavailable
                }
            })?;
        let access = resolve_resource_access(
            &self.resources,
            &authorization,
            ResourceKind::FileSystem,
            resource_id.as_uuid(),
        )
        .await
        .map_err(|error| match error {
            StatusCode::SERVICE_UNAVAILABLE => StorageSocketAuthorizationError::ServiceUnavailable,
            _ => StorageSocketAuthorizationError::InvalidToken,
        })?;
        if !(access.can_read || access.can_write) {
            return Err(StorageSocketAuthorizationError::InvalidToken);
        }
        Ok(StorageSocketAccess {
            subject: authorization.subject,
            application_id: authorization.application_id,
            read: access.can_read,
            write: access.can_write,
            expires_at: authorization.expires_at,
            session: ResourceFiles {
                resources: self.resources.clone(),
                owner: access.owner,
                id: resource_id.as_uuid(),
            },
        })
    }
}

fn unix_time_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            duration
                .as_secs()
                .min(i64::MAX as u64)
                .try_into()
                .unwrap_or(i64::MAX)
        })
}
fn storage_authorization(
    response: IntrospectionResponse,
) -> Result<StorageAuthorization, StorageAuthorizationError> {
    let claims = response.claims;
    if claims.r#type != TokenType::Bearer
        || claims.r#use != TokenUse::Access
        || claims.principal_type != PrincipalType::User
        || claims.nbf > unix_time_seconds()
        || claims.exp <= unix_time_seconds()
    {
        return Err(StorageAuthorizationError::InvalidToken);
    }
    let resource = claims
        .resource
        .filter(|resource| claims.aud == *resource)
        .ok_or(StorageAuthorizationError::InvalidToken)?;
    let [AuthorizationDetail::Storage(detail)] = claims
        .authorization_details
        .as_deref()
        .ok_or(StorageAuthorizationError::InvalidToken)?
    else {
        return Err(StorageAuthorizationError::InvalidToken);
    };
    let can_read = detail.actions.contains(&StorageAuthorizationAction::Read);
    let can_write = detail.actions.contains(&StorageAuthorizationAction::Write);
    if !can_read && !can_write {
        return Err(StorageAuthorizationError::InvalidToken);
    }
    Ok(StorageAuthorization {
        subject: claims.sub,
        application_id: response.application_id,
        resource,
        expires_at: claims.exp,
        can_read,
        can_write,
    })
}

#[cfg(test)]
mod tests {
    use of_model::contract::{
        authorization_details::{
            AuthorizationDetail, StorageAuthorizationAction, StorageAuthorizationDetail,
        },
        principal_type::PrincipalType,
        standard_claims::StandardClaims,
        token_type::TokenType,
        token_use::TokenUse,
    };
    use of_model::idp::contract::introspection_response::IntrospectionResponse;

    use crate::router::storage_authorization::StorageAuthorizationError;

    use super::storage_authorization;

    fn response() -> IntrospectionResponse {
        IntrospectionResponse {
            claims: StandardClaims {
                r#type: TokenType::Bearer,
                r#use: TokenUse::Access,
                exp: i64::MAX,
                iat: 1,
                nbf: 1,
                iss: "https://idp.example".to_owned(),
                aud: "storage:filesystems".to_owned(),
                client_id: "desktop".to_owned(),
                sub: "user-1".to_owned(),
                principal_type: PrincipalType::User,
                resource: Some("storage:filesystems".to_owned()),
                authorization_details: Some(vec![AuthorizationDetail::Storage(
                    StorageAuthorizationDetail {
                        actions: vec![StorageAuthorizationAction::Read],
                    },
                )]),
                scope: Vec::new(),
            },
            application_id: "application-1".to_owned(),
        }
    }

    #[test]
    fn accepts_user_storage_access_and_preserves_namespace_fields() {
        let authorization =
            storage_authorization(response()).expect("valid user storage access must be accepted");
        assert_eq!(authorization.subject, "user-1");
        assert_eq!(authorization.application_id, "application-1");
        assert_eq!(authorization.resource, "storage:filesystems");
        assert_eq!(authorization.expires_at, i64::MAX);
        assert!(authorization.can_read);
        assert!(!authorization.can_write);
    }

    #[test]
    fn rejects_expired_access_tokens() {
        let mut response = response();
        response.claims.exp = 0;
        assert_eq!(
            storage_authorization(response),
            Err(StorageAuthorizationError::InvalidToken)
        );
    }

    #[test]
    fn rejects_client_principals_for_user_storage_access() {
        let mut response = response();
        response.claims.principal_type = PrincipalType::Client;
        storage_authorization(response).unwrap_err();
    }

    #[test]
    fn rejects_mismatched_resource_audience() {
        let mut response = response();
        response.claims.aud = "another-resource".to_owned();
        storage_authorization(response).unwrap_err();
    }

    #[test]
    fn rejects_empty_storage_actions() {
        let mut response = response();
        response.claims.authorization_details = Some(vec![AuthorizationDetail::Storage(
            StorageAuthorizationDetail {
                actions: Vec::new(),
            },
        )]);
        storage_authorization(response).unwrap_err();
    }
}
