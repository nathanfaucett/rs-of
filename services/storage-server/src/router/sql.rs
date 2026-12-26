use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
pub use of_model::server::storage::sql::DatabaseFailure;
use of_model::server::storage::sql::{
    SqlChangeWatermark, SqlChangesRequest, SqlChangesResponse, SqlRequest, SqlResponse, SqlResult,
    SqlValue,
};
use of_model::storage::{database_resource::DatabaseId, resource_catalog::ResourceKind};
use ofdb_sql::{
    DataDefinition, ErrorKind, Query, QueryColumn, QueryExpr, QueryParams, SqlTranslator,
    Statement, Translator, Value,
};
use storage_service::{ResourceOwner, database_runtime::DatabaseRuntime};

use super::{ResourceState, authorization, namespace};
use crate::router::{
    resource_access::resolve_resource_access, storage_authorization::StorageAuthorization,
};

async fn sql_scope(
    runtime: &DatabaseRuntime,
    auth: &StorageAuthorization,
    id: DatabaseId,
    reads: bool,
    writes: bool,
) -> Result<ResourceOwner, SqlError> {
    let access = resolve_resource_access(Some(runtime), None, auth, ResourceKind::Sql, id)
        .await
        .map_err(status)?;
    if (reads && !access.can_read) || (writes && !access.can_write) {
        return Err(status(StatusCode::FORBIDDEN));
    }
    Ok(access.owner)
}

fn into_owner(value: SqlValue) -> Result<Value, SqlError> {
    Ok(match value {
        SqlValue::Null => Value::Null,
        SqlValue::Boolean(value) => Value::Bool(value),
        SqlValue::Integer(value) => Value::Integer(value.parse().map_err(|_| invalid())?),
        SqlValue::Float(value) if value.is_finite() => Value::Float(value),
        SqlValue::Text(value) => Value::Text(value),
        SqlValue::Uuid(value) => Value::Uuid(value.parse().map_err(|_| invalid())?),
        SqlValue::Blob(value) => Value::Blob(value),
        SqlValue::Float(_) => return Err(invalid()),
    })
}

fn from_owner(value: Value) -> Result<SqlValue, SqlError> {
    Ok(match value {
        Value::Null => SqlValue::Null,
        Value::Bool(value) => SqlValue::Boolean(value),
        Value::Integer(value) => SqlValue::Integer(value.to_string()),
        Value::Float(value) if value.is_finite() => SqlValue::Float(value),
        Value::Text(value) => SqlValue::Text(value),
        Value::Uuid(value) => SqlValue::Uuid(value.to_string()),
        Value::Blob(value) => SqlValue::Blob(value),
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(DatabaseFailure {
                    code: "unsupportedValue",
                }),
            ));
        }
    })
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

fn bounded_columns(columns: &[QueryColumn]) -> bool {
    columns.len() <= 128
        && columns.iter().enumerate().all(|(index, column)| {
            (column.column != "*" || columns.len() == 1)
                && !columns[..index]
                    .iter()
                    .any(|previous| previous.column == column.column)
        })
}

fn bounded_predicate(expression: &QueryExpr, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    match expression {
        QueryExpr::Value(_) => true,
        QueryExpr::Not(value) | QueryExpr::IsNull(value) | QueryExpr::IsNotNull(value) => {
            bounded_predicate(value, depth + 1)
        }
        QueryExpr::Equals(left, right)
        | QueryExpr::NotEquals(left, right)
        | QueryExpr::LessThan(left, right)
        | QueryExpr::LessThanOrEquals(left, right)
        | QueryExpr::GreaterThan(left, right)
        | QueryExpr::GreaterThanOrEquals(left, right)
        | QueryExpr::And(left, right)
        | QueryExpr::Or(left, right) => {
            bounded_predicate(left, depth + 1) && bounded_predicate(right, depth + 1)
        }
        QueryExpr::InList { expr, list, .. } => {
            bounded_predicate(expr, depth + 1)
                && list.iter().all(|value| bounded_predicate(value, depth + 1))
        }
        _ => false,
    }
}

fn bounded_statement(statement: &Statement) -> bool {
    let predicate = |predicate: &Option<QueryExpr>| {
        predicate
            .as_ref()
            .is_none_or(|expression| bounded_predicate(expression, 0))
    };
    let returning = |columns: &Option<Vec<String>>| {
        columns.as_ref().is_none_or(|columns| {
            columns.len() <= 128
                && columns.iter().enumerate().all(|(index, column)| {
                    (column != "*" || columns.len() == 1) && !columns[..index].contains(column)
                })
        })
    };
    match statement {
        Statement::DataDefinition(
            DataDefinition::CreateTable { .. } | DataDefinition::CreateTableWithIndexes { .. },
        ) => true,
        Statement::Query(Query::Select(query)) => {
            query.from.joins.is_empty()
                && query.text_concats.iter().all(Option::is_none)
                && !query.distinct
                && query.aggregates.is_empty()
                && query.group_by.is_empty()
                && query.having.is_none()
                && bounded_columns(&query.projection)
                && predicate(&query.predicate)
        }
        Statement::Query(Query::Insert(query)) => returning(&query.returning),
        Statement::Query(Query::InsertValues(query)) => returning(&query.returning),
        Statement::Query(Query::Update(query)) => {
            query.from.joins.is_empty()
                && predicate(&query.predicate)
                && query
                    .returning
                    .as_ref()
                    .is_none_or(|columns| bounded_columns(columns))
        }
        Statement::Query(Query::Delete(query)) => {
            query.from.joins.is_empty()
                && predicate(&query.predicate)
                && query
                    .returning
                    .as_ref()
                    .is_none_or(|columns| bounded_columns(columns))
        }
        _ => false,
    }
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
#[allow(
    clippy::significant_drop_tightening,
    reason = "Transaction guard held for entire operation"
)]
pub async fn execute_sql(
    State(state): State<ResourceState>,
    headers: HeaderMap,
    Path(id): Path<DatabaseId>,
    request: Result<Json<SqlRequest>, JsonRejection>,
) -> Result<Json<SqlResponse>, SqlError> {
    let auth = authorization(&state, &headers, "storage:databases")
        .await
        .map_err(status)?;
    let (_, can_read, can_write) = namespace(auth.clone(), "storage:databases").map_err(status)?;
    let Json(request) = request.map_err(|error| {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            status(StatusCode::PAYLOAD_TOO_LARGE)
        } else {
            invalid()
        }
    })?;
    if request.statements.is_empty() || request.statements.len() > 32 {
        return Err(invalid());
    }
    let mut statements = Vec::new();
    let mut reads = false;
    let mut writes = false;
    for entry in request.statements {
        if entry.sql.len() > 16 * 1024 || entry.params.len() > 128 {
            return Err(invalid());
        }
        let params = QueryParams::Positional(
            entry
                .params
                .into_iter()
                .map(into_owner)
                .collect::<Result<_, _>>()?,
        );
        let translated = SqlTranslator
            .translate_with_params(&entry.sql, Some(&params))
            .await
            .map_err(|_| invalid())?;
        for statement in translated {
            if matches!(statement, Statement::Query(Query::Select(_))) {
                reads = true;
            } else {
                writes = true;
                reads |= match &statement {
                    Statement::Query(Query::Insert(query)) => query.returning.is_some(),
                    Statement::Query(Query::InsertValues(query)) => query.returning.is_some(),
                    Statement::Query(Query::Update(query)) => query.returning.is_some(),
                    Statement::Query(Query::Delete(query)) => query.returning.is_some(),
                    _ => false,
                };
            }
            statements.push(statement);
        }
        if statements.len() > 32 {
            return Err(invalid());
        }
    }
    if statements.is_empty() || !statements.iter().all(bounded_statement) {
        return Err(invalid());
    }
    if (reads && !can_read) || (writes && !can_write) {
        return Err(status(StatusCode::FORBIDDEN));
    }
    let runtime = state
        .databases
        .as_ref()
        .ok_or_else(|| status(StatusCode::SERVICE_UNAVAILABLE))?;
    let scope = sql_scope(runtime, &auth, id, reads, writes).await?;
    let database = runtime
        .open_existing(&scope, id)
        .map_err(runtime_error)?
        .ok_or_else(|| status(StatusCode::NOT_FOUND))?;
    let current = authorization(&state, &headers, "storage:databases")
        .await
        .map_err(status)?;
    if current.subject != auth.subject || current.application_id != auth.application_id {
        return Err(status(StatusCode::UNAUTHORIZED));
    }
    let client = database.client();
    let mut transaction = client.transaction().await.map_err(|_| failed())?;
    transaction
        .set_read_limits(65_536, 8 * 1024 * 1024)
        .await
        .map_err(|_| status(StatusCode::SERVICE_UNAVAILABLE))?;
    runtime
        .require_local_copy(&scope, id)
        .map_err(runtime_error)?;
    if sql_scope(runtime, &current, id, reads, writes).await? != scope {
        return Err(status(StatusCode::NOT_FOUND));
    }
    let results = transaction.execute(statements).await.map_err(|error| {
        if error.kind == ErrorKind::LimitExceeded {
            status(StatusCode::PAYLOAD_TOO_LARGE)
        } else {
            failed()
        }
    })?;
    if results
        .iter()
        .map(|result| result.rows.len())
        .sum::<usize>()
        > 1000
    {
        return Err(status(StatusCode::PAYLOAD_TOO_LARGE));
    }
    let response = SqlResponse {
        results: results
            .into_iter()
            .map(|result| {
                Ok(SqlResult {
                    columns: result
                        .columns
                        .into_iter()
                        .map(|column| column.name)
                        .collect(),
                    rows: result
                        .rows
                        .into_iter()
                        .map(|row| row.values.into_iter().map(from_owner).collect())
                        .collect::<Result<_, _>>()?,
                })
            })
            .collect::<Result<_, SqlError>>()?,
    };
    if serde_json::to_vec(&response).map_err(|_| failed())?.len() > 1024 * 1024 {
        return Err(status(StatusCode::PAYLOAD_TOO_LARGE));
    }
    runtime
        .require_local_copy(&scope, id)
        .map_err(runtime_error)?;
    if sql_scope(runtime, &current, id, reads, writes).await? != scope {
        return Err(status(StatusCode::NOT_FOUND));
    }
    transaction.commit().await.map_err(|_| failed())?;
    let current = authorization(&state, &headers, "storage:databases")
        .await
        .map_err(status)?;
    if current.subject != auth.subject || current.application_id != auth.application_id {
        return Err(status(StatusCode::UNAUTHORIZED));
    }
    runtime
        .require_local_copy(&scope, id)
        .map_err(runtime_error)?;
    if sql_scope(runtime, &current, id, reads, writes).await? != scope {
        return Err(status(StatusCode::NOT_FOUND));
    }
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
    let runtime = state
        .databases
        .as_ref()
        .ok_or_else(|| status(StatusCode::SERVICE_UNAVAILABLE))?;
    let mut watermarks = Vec::new();
    for raw_id in request.database_ids {
        let id = raw_id.parse::<DatabaseId>().map_err(|_| invalid())?;
        let owner = match sql_scope(runtime, &auth, id, true, false).await {
            Ok(owner) => owner,
            Err((StatusCode::NOT_FOUND | StatusCode::FORBIDDEN, _)) => continue,
            Err(error) => return Err(error),
        };
        let unavailable = || status(StatusCode::SERVICE_UNAVAILABLE);
        let database = runtime
            .open_existing_for_pull(&owner, id)
            .map_err(runtime_error)?
            .ok_or_else(unavailable)?;
        let watermark = database
            .change_watermark()
            .map_err(|_| unavailable())?
            .ok_or_else(unavailable)?;
        watermarks.push(SqlChangeWatermark {
            database_id: raw_id,
            watermark,
        });
    }
    Ok(Json(SqlChangesResponse { watermarks }))
}
