use libsql::{Connection, params};
use query::{QueryError, QueryErrorKind};
use schema::{ColumnSchema, IndexSchema, SchemaSnapshot, TableSchema};
use value::{Value, ValueType};

use crate::libsql_backend::{error, unsupported};

pub async fn snapshot(
    connection: &Connection,
    tables: &[String],
    indices: Option<Vec<String>>,
) -> Result<SchemaSnapshot, QueryError> {
    let mut rows = connection.query(
        "SELECT name FROM pragma_table_list WHERE schema = 'main' AND type = 'table' AND name NOT GLOB 'sqlite_*' ORDER BY name",
        (),
    ).await.map_err(|source| error(&source))?;
    let mut snapshot = SchemaSnapshot::default();
    while let Some(row) = rows.next().await.map_err(|source| error(&source))? {
        snapshot
            .table_names
            .push(row.get::<String>(0).map_err(|source| error(&source))?);
    }
    if !tables
        .iter()
        .all(|table| snapshot.table_names.contains(table))
    {
        return Ok(snapshot);
    }

    let mut default_indices = Vec::new();
    for table in tables {
        snapshot.tables.push(table_schema(connection, table).await?);
        if indices.is_none() {
            let mut rows = connection
                .query(
                    "SELECT name FROM pragma_index_list(?) WHERE origin <> 'pk' ORDER BY name",
                    params![table.as_str()],
                )
                .await
                .map_err(|source| error(&source))?;
            while let Some(row) = rows.next().await.map_err(|source| error(&source))? {
                default_indices.push(row.get::<String>(0).map_err(|source| error(&source))?);
            }
        }
    }
    for index in indices.unwrap_or(default_indices) {
        snapshot
            .indices
            .push(index_schema(connection, index).await?);
    }
    Ok(snapshot)
}

async fn table_schema(connection: &Connection, name: &str) -> Result<TableSchema, QueryError> {
    let mut rows = connection
        .query(
            "SELECT strict FROM pragma_table_list WHERE schema = 'main' AND name = ?",
            params![name],
        )
        .await
        .map_err(|source| error(&source))?;
    let row = rows
        .next()
        .await
        .map_err(|source| error(&source))?
        .ok_or_else(missing_schema)?;
    if row.get::<i64>(0).map_err(|source| error(&source))? != 1 {
        return Err(unsupported("non-STRICT tables"));
    }

    let mut rows = connection
        .query(
            "SELECT name, type, dflt_value, pk, hidden FROM pragma_table_xinfo(?) ORDER BY cid",
            params![name],
        )
        .await
        .map_err(|source| error(&source))?;
    let mut columns = Vec::new();
    while let Some(row) = rows.next().await.map_err(|source| error(&source))? {
        if row.get::<i64>(4).map_err(|source| error(&source))? != 0 {
            return Err(unsupported("hidden or generated columns"));
        }
        let kind = match row
            .get::<String>(1)
            .map_err(|source| error(&source))?
            .to_ascii_uppercase()
            .as_str()
        {
            "INTEGER" | "INT" => ValueType::Integer,
            "REAL" => ValueType::Float,
            "TEXT" => ValueType::Text,
            "BLOB" => ValueType::Blob,
            _ => return Err(unsupported("column type")),
        };
        let default: Option<String> = row.get(2).map_err(|source| error(&source))?;
        columns.push(ColumnSchema {
            name: row.get(0).map_err(|source| error(&source))?,
            r#type: kind,
            primary_key: row.get::<i64>(3).map_err(|source| error(&source))? != 0,
            default: default_value(kind, default.as_deref())?,
        });
    }
    Ok(TableSchema {
        name: name.into(),
        columns,
    })
}

async fn index_schema(connection: &Connection, name: String) -> Result<IndexSchema, QueryError> {
    let mut rows = connection.query(
        "SELECT s.tbl_name, i.[unique], i.partial, i.origin FROM sqlite_schema s JOIN pragma_index_list(s.tbl_name) i ON i.name = s.name WHERE s.type = 'index' AND s.name = ?",
        params![name.as_str()],
    ).await.map_err(|source| error(&source))?;
    let row = rows
        .next()
        .await
        .map_err(|source| error(&source))?
        .ok_or_else(missing_schema)?;
    if row.get::<i64>(2).map_err(|source| error(&source))? != 0
        || row.get::<String>(3).map_err(|source| error(&source))? != "c"
    {
        return Err(unsupported("partial or implicit indexes"));
    }
    let table_name = row.get(0).map_err(|source| error(&source))?;
    let unique = row.get::<i64>(1).map_err(|source| error(&source))? != 0;
    let mut rows = connection
        .query(
            "SELECT cid, [desc], coll FROM pragma_index_xinfo(?) WHERE key = 1 ORDER BY seqno",
            params![name.as_str()],
        )
        .await
        .map_err(|source| error(&source))?;
    let mut column_indices = Vec::new();
    while let Some(row) = rows.next().await.map_err(|source| error(&source))? {
        if row.get::<i64>(1).map_err(|source| error(&source))? != 0
            || row.get::<String>(2).map_err(|source| error(&source))? != "BINARY"
        {
            return Err(unsupported("descending or collated indexes"));
        }
        let index = u32::try_from(row.get::<i64>(0).map_err(|source| error(&source))?)
            .map_err(|_source| unsupported("expression indexes"))?;
        column_indices.push(index);
    }
    Ok(IndexSchema {
        name,
        table_name,
        column_indices,
        unique,
    })
}

fn default_value(kind: ValueType, sql: Option<&str>) -> Result<Value, QueryError> {
    let Some(sql) = sql.filter(|sql| !sql.eq_ignore_ascii_case("NULL")) else {
        return Ok(Value::Null);
    };
    match kind {
        ValueType::Integer => sql.parse().ok().map(Value::Integer),
        ValueType::Float => sql
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map(Value::Float),
        ValueType::Text => sql
            .strip_prefix('\'')
            .and_then(|sql| sql.strip_suffix('\''))
            .filter(|sql| sql.split("''").all(|part| !part.contains('\'')))
            .map(|sql| Value::Text(sql.replace("''", "'"))),
        _ => None,
    }
    .ok_or_else(|| unsupported("column default"))
}

fn missing_schema() -> QueryError {
    QueryError::new(QueryErrorKind::Validation, "libSQL schema does not exist")
}
