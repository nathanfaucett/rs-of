use of_model::server::storage::sql::{SqlResponse, SqlResult, SqlStatement, SqlValue};
use ofdb_sql::{
    DataDefinition, ErrorKind, Query, QueryColumn, QueryExpr, QueryParams, QueryResult,
    SqlTranslator, Statement, Translator, Value,
};

use super::api::Failure;

const MAX_STATEMENTS: usize = 32;
const MAX_SQL_BYTES: usize = 16 * 1024;
const MAX_PARAMETERS: usize = 128;
const MAX_ROWS: usize = 1000;
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// A bounded statement batch and the operations that it performs.
#[derive(Default)]
pub(super) struct Batch {
    pub statements: Vec<Statement>,
    pub reads: bool,
    pub writes: bool,
}

pub(super) async fn parse(entries: Vec<SqlStatement>) -> Result<Batch, Failure> {
    let mut batch = Batch::default();
    if entries.len() > MAX_STATEMENTS {
        return Err(Failure::Malformed);
    }
    for entry in entries {
        if entry.sql.len() > MAX_SQL_BYTES || entry.params.len() > MAX_PARAMETERS {
            return Err(Failure::Malformed);
        }
        let params = entry
            .params
            .into_iter()
            .map(into_owner)
            .collect::<Result<_, _>>()?;
        let translated = SqlTranslator
            .translate_with_params(&entry.sql, Some(&QueryParams::Positional(params)))
            .await
            .map_err(|_| Failure::Malformed)?;
        for statement in translated {
            let returns = match &statement {
                Statement::Query(Query::Select(_)) => true,
                Statement::Query(Query::Insert(query)) => query.returning.is_some(),
                Statement::Query(Query::InsertValues(query)) => query.returning.is_some(),
                Statement::Query(Query::Update(query)) => query.returning.is_some(),
                Statement::Query(Query::Delete(query)) => query.returning.is_some(),
                _ => false,
            };
            batch.reads |= returns;
            batch.writes |= !matches!(statement, Statement::Query(Query::Select(_)));
            batch.statements.push(statement);
        }
        if batch.statements.len() > MAX_STATEMENTS {
            return Err(Failure::Malformed);
        }
    }
    if batch.statements.is_empty() || !batch.statements.iter().all(bounded_statement) {
        return Err(Failure::Malformed);
    }
    Ok(batch)
}

pub(super) fn response(results: Vec<QueryResult>) -> Result<SqlResponse, Failure> {
    if results
        .iter()
        .map(|result| result.rows.len())
        .sum::<usize>()
        > MAX_ROWS
    {
        return Err(Failure::TooLarge);
    }
    let results = results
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
        .collect::<Result<_, Failure>>()?;
    let response = SqlResponse { results };
    let size = serde_json::to_vec(&response)
        .map_err(|_| Failure::ExecutionFailed)?
        .len();
    if size > MAX_RESPONSE_BYTES {
        return Err(Failure::TooLarge);
    }
    Ok(response)
}

#[allow(clippy::needless_pass_by_value, reason = "Error is inspected for kind")]
pub(super) fn failure(error: ofdb_sql::Error) -> Failure {
    if error.kind == ErrorKind::LimitExceeded {
        Failure::TooLarge
    } else {
        Failure::ExecutionFailed
    }
}

fn into_owner(value: SqlValue) -> Result<Value, Failure> {
    Ok(match value {
        SqlValue::Null => Value::Null,
        SqlValue::Boolean(value) => Value::Bool(value),
        SqlValue::Integer(value) => Value::Integer(value.parse().map_err(|_| Failure::Malformed)?),
        SqlValue::Float(value) if value.is_finite() => Value::Float(value),
        SqlValue::Text(value) => Value::Text(value),
        SqlValue::Uuid(value) => Value::Uuid(value.parse().map_err(|_| Failure::Malformed)?),
        SqlValue::Blob(value) => Value::Blob(value),
        SqlValue::Float(_) => return Err(Failure::Malformed),
    })
}

fn from_owner(value: Value) -> Result<SqlValue, Failure> {
    Ok(match value {
        Value::Null => SqlValue::Null,
        Value::Bool(value) => SqlValue::Boolean(value),
        Value::Integer(value) => SqlValue::Integer(value.to_string()),
        Value::Float(value) if value.is_finite() => SqlValue::Float(value),
        Value::Text(value) => SqlValue::Text(value),
        Value::Uuid(value) => SqlValue::Uuid(value.to_string()),
        Value::Blob(value) => SqlValue::Blob(value),
        _ => return Err(Failure::UnsupportedValue),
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
