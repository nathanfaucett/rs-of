use axum::{Json, extract::State, http::StatusCode};
#[utoipa::path(
    get,
    path = "/health",
    responses(
        (status = OK, description = "Local service is active", body = ()),
        (status = SERVICE_UNAVAILABLE, description = "Local service is not active")
    )
)]
pub async fn health(State(ready): State<bool>) -> Result<Json<()>, StatusCode> {
    if !ready {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    Ok(Json(()))
}
