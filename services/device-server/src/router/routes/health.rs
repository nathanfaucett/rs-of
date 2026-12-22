use axum::{Json, extract::State, http::StatusCode};
use of_model::contract::{health_response::HealthResponse, health_status::HealthStatus};

#[utoipa::path(
    get,
    path = "/health",
    responses(
        (status = OK, description = "Local service is active", body = HealthResponse),
        (status = SERVICE_UNAVAILABLE, description = "Local service is not active")
    )
)]
pub(crate) async fn health(State(ready): State<bool>) -> Result<Json<HealthResponse>, StatusCode> {
    if !ready {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    Ok(Json(HealthResponse {
        database: HealthStatus::Healthy,
    }))
}
