use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
use data_node::resources::{
    Stopped,
    api::{Done, Failure, Open, Session, Watermark},
};
pub use of_model::server::storage::sql::DatabaseFailure;
use of_model::server::storage::sql::{
    SqlChangeWatermark, SqlChangesRequest, SqlChangesResponse, SqlRequest, SqlResponse,
};
use of_model::storage::{database_resource::DatabaseId, resource_catalog::ResourceKind};

use super::{ResourceState, authorization};
use crate::router::{
    resource_access::{ResourceAccess, resolve_resource_access},
    storage_authorization::StorageAuthorization,
};

async fn sql_scope(
    state: &ResourceState,
    auth: &StorageAuthorization,
    id: DatabaseId,
) -> Result<ResourceAccess, SqlError> {
    resolve_resource_access(&state.resources, auth, ResourceKind::Sql, id)
        .await
        .map_err(status)
}

pub(super) type SqlError = (StatusCode, Json<DatabaseFailure>);

const fn invalid() -> SqlError {
    (
        StatusCode::BAD_REQUEST,
        Json(DatabaseFailure {
            code: "invalidRequest",
        }),
    )
}

const fn failed() -> SqlError {
    (
        StatusCode::BAD_REQUEST,
        Json(DatabaseFailure {
            code: "executionFailed",
        }),
    )
}

pub(super) fn status(status: StatusCode) -> SqlError {
    let code = match status {
        StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => "invalidRequest",
        StatusCode::GONE => "deleted",
        StatusCode::UNAUTHORIZED => "unauthorized",
        StatusCode::FORBIDDEN => "forbidden",
        StatusCode::NOT_FOUND => "notFound",
        StatusCode::CONFLICT => "localCopyFenced",
        StatusCode::PAYLOAD_TOO_LARGE => "limitExceeded",
        _ => "unavailable",
    };
    (status, Json(DatabaseFailure { code }))
}

#[allow(clippy::needless_pass_by_value, reason = "Error is inspected for kind")]
fn runtime_error(error: std::io::Error) -> SqlError {
    status(if error.kind() == std::io::ErrorKind::PermissionDenied {
        StatusCode::CONFLICT
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    })
}

fn session_error(failure: Failure) -> SqlError {
    status(match failure {
        Failure::Malformed => return invalid(),
        Failure::UnsupportedValue => {
            return (
                StatusCode::BAD_REQUEST,
                Json(DatabaseFailure {
                    code: "unsupportedValue",
                }),
            );
        }
        Failure::Denied => StatusCode::FORBIDDEN,
        Failure::NotFound => StatusCode::NOT_FOUND,
        Failure::Fenced => StatusCode::CONFLICT,
        Failure::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        Failure::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        _ => return failed(),
    })
}

#[utoipa::path(post, path = "/storage/databases/{database_id}/sql",
    params(("database_id" = String, Path, description = "Database resource ID")),
    request_body = SqlRequest,
    responses((status = 200, description = "Complete atomic SQL batch", body = SqlResponse),
        (status = 400, description = "Invalid SQL, parameters or execution failure", body = DatabaseFailure),
        (status = 401, description = "Invalid database authorization", body = DatabaseFailure),
        (status = 403, description = "Parsed actions denied", body = DatabaseFailure),
        (status = 404, description = "Resource absent or deleted", body = DatabaseFailure),
        (status = 409, description = "Local copy fenced", body = DatabaseFailure),
        (status = 413, description = "Request or result limit exceeded", body = DatabaseFailure),
        (status = 503, description = "Content or authorization unavailable", body = DatabaseFailure)),
    security(("authorization" = [])),
    tag = "resources::sql")]
pub async fn execute_sql(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path(id): Path<DatabaseId>,
    request: Result<Json<SqlRequest>, JsonRejection>,
) -> Result<Json<SqlResponse>, SqlError> {
    let auth = authorization(&state, &headers, "storage:databases")
        .await
        .map_err(status)?;
    let Json(request) = request.map_err(|error| {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            status(StatusCode::PAYLOAD_TOO_LARGE)
        } else {
            invalid()
        }
    })?;
    let access = sql_scope(&state, &auth, id).await?;
    let check = || async {
        let current = authorization(&state, &headers, "storage:databases")
            .await
            .map_err(status)?;
        if current.subject != auth.subject || current.application_id != auth.application_id {
            return Err(status(StatusCode::UNAUTHORIZED));
        }
        let now = sql_scope(&state, &current, id).await?;
        if now.owner != access.owner {
            return Err(status(StatusCode::NOT_FOUND));
        }
        if (access.can_read && !now.can_read) || (access.can_write && !now.can_write) {
            return Err(status(StatusCode::FORBIDDEN));
        }
        Ok(())
    };
    let session = state
        .resources
        .open(&Open {
            owner: access.owner.clone(),
            id,
            read: access.can_read,
            write: access.can_write,
            session: Session::SqlExecute(request.statements),
        })
        .await
        .map_err(session_error)?;
    let done = session
        .finish(check)
        .await
        .map_err(|stopped| match stopped {
            Stopped::Refused(error) => error,
            Stopped::Failed(failure) => session_error(failure),
        })?;
    let Done::Executed(response) = done else {
        return Err(failed());
    };
    check().await?;
    Ok(Json(response))
}

#[utoipa::path(post, path = "/storage/databases/changes",
    request_body = SqlChangesRequest,
    responses((status = 200, description = "Current watermarks of readable SQL Resources", body = SqlChangesResponse),
        (status = 400, description = "Invalid request", body = DatabaseFailure),
        (status = 401, description = "Invalid database authorization", body = DatabaseFailure),
        (status = 403, description = "Read action denied", body = DatabaseFailure),
        (status = 409, description = "Local copy fenced", body = DatabaseFailure),
        (status = 503, description = "Content or authorization unavailable", body = DatabaseFailure)),
    security(("authorization" = [])),
    tag = "resources::sql")]
pub async fn check_sql_changes(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    request: Result<Json<SqlChangesRequest>, JsonRejection>,
) -> Result<Json<SqlChangesResponse>, SqlError> {
    let auth = authorization(&state, &headers, "storage:databases")
        .await
        .map_err(status)?;
    if !auth.can_read {
        return Err(status(StatusCode::FORBIDDEN));
    }
    let Json(request) = request.map_err(|_| invalid())?;
    if !(1..=128).contains(&request.database_ids.len()) {
        return Err(invalid());
    }
    let mut watermarks = Vec::new();
    for raw_id in request.database_ids {
        let id = raw_id.parse::<DatabaseId>().map_err(|_| invalid())?;
        let access = match sql_scope(&state, &auth, id).await {
            Ok(access) => access,
            Err((StatusCode::NOT_FOUND | StatusCode::FORBIDDEN, _)) => continue,
            Err(error) => return Err(error),
        };
        let watermark = state
            .resources
            .call(Watermark {
                owner: access.owner,
                kind: ResourceKind::Sql,
                id,
            })
            .await
            .map_err(runtime_error)?
            .ok_or_else(|| status(StatusCode::SERVICE_UNAVAILABLE))?;
        watermarks.push(SqlChangeWatermark {
            database_id: raw_id,
            watermark,
        });
    }
    Ok(Json(SqlChangesResponse { watermarks }))
}
