use axum::{Router, extract::Request, http::StatusCode, response::IntoResponse};
use tower::ServiceExt;
use tower_http::cors::CorsLayer;

/// Node browser policy: every origin, method, and header reaches the Node API.
///
/// Browser applications run on any host, including public hosting, so origin
/// allowlists do not decide access. Authorization stays on capability and token
/// checks, not on the request origin.
pub fn node_cors() -> CorsLayer {
    CorsLayer::very_permissive().allow_private_network(true)
}

/// Routes each request to its owner prefix.
///
/// # Panics
/// Panics if an owner router violates Axum's infallible response contract.
pub fn compose_router(idp: Router, management: Router, device: Router, storage: Router) -> Router {
    Router::new().fallback(move |request: Request| {
        let router = match request.uri().path().split('/').nth(1) {
            Some("idp") => Some(idp.clone()),
            Some("management") => Some(management.clone()),
            Some("device") => Some(device.clone()),
            Some("storage") => Some(storage.clone()),
            _ => None,
        };
        async move {
            match router {
                Some(router) => router
                    .oneshot(request)
                    .await
                    .expect("infallible owner router"),
                None => StatusCode::NOT_FOUND.into_response(),
            }
        }
    })
}
