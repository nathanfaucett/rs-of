#![allow(
    clippy::absolute_paths,
    clippy::needless_pass_by_value,
    dead_code,
    reason = "integration scenarios exercise generated client APIs end to end"
)]
use std::sync::Arc;

use idp_server::IdpRuntime;
use storage_server::IdpClient;

pub fn storage_introspection_error(
    error: of_model::idp::contract::ErrorResponse,
) -> storage_server::IdpIntrospectionError {
    use of_model::idp::contract::ErrorCode;
    use storage_server::IdpIntrospectionError;

    match error.error {
        ErrorCode::ServerError | ErrorCode::TemporarilyUnavailable => {
            IdpIntrospectionError::ServiceUnavailable
        }
        _ => IdpIntrospectionError::InvalidToken,
    }
}

pub fn local_storage_idp_client(idp: Arc<IdpRuntime>) -> IdpClient {
    IdpClient::local(move |token| {
        let idp = Arc::clone(&idp);
        async move {
            idp.authorize_storage_bearer(&token)
                .await
                .map_err(storage_introspection_error)
        }
    })
}
