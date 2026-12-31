use axum::{
    Json,
    extract::State,
    http::header::{CACHE_CONTROL, HeaderName},
};
use of_model::idp::contract::{
    authorization_server_metadata::AuthorizationServerMetadata, error_response::ErrorResponse,
    jwks::Jwks,
};

use crate::router::state::RouterState;

#[utoipa::path(get, path = "/.well-known/jwks.json", responses((status = 200, description = "JWKS", body = Jwks)))]
pub async fn jwks(
    State(state): State<RouterState>,
) -> Result<([(HeaderName, &'static str); 1], Json<Jwks>), ErrorResponse> {
    let jwks = state.oauth2_service.list_jwks().await?;
    Ok(([(CACHE_CONTROL, "no-store")], Json(jwks)))
}

#[utoipa::path(get, path = "/.well-known/openid-configuration", responses((status = 200, description = "OIDC configuration", body = AuthorizationServerMetadata)))]
pub async fn openid_configuration(
    State(state): State<RouterState>,
) -> Result<Json<AuthorizationServerMetadata>, ErrorResponse> {
    Ok(Json(state.oauth2_service.metadata(&state.api_base_uri)))
}
