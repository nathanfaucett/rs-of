use std::{str::FromStr, sync::Arc};

use query::{QueryError, QueryErrorKind, QueryResult, QueryResultColumn, Statement};
use schema::{ColumnSchema, IndexSchema, SchemaSnapshot, TableSchema};
use tokio::task::JoinHandle;
use tokio_postgres::{
    Config, NoTls,
    config::SslMode,
    error::SqlState,
    types::{ToSql, Type},
};
use value::{Row, Value, ValueType};

use crate::{
    PostgresStatement,
    postgres_statement::{ident, unsupported},
};

#[derive(Clone)]
pub struct PostgresBackend {
    config: Arc<Config>,
}

impl PostgresBackend {
    pub async fn connect(config: &str) -> Result<Self, QueryError> {
        let config = Config::from_str(config)
            .map_err(|error| QueryError::new(QueryErrorKind::Validation, error.to_string()))?;
        if config.get_ssl_mode() != SslMode::Disable {
            return Err(QueryError::new(
                QueryErrorKind::Validation,
                "PostgreSQL requires explicit sslmode=disable; use a Unix socket or a trusted TLS tunnel",
            ));
        }
        let backend = Self {
            config: Arc::new(config),
        };
        backend.transaction().await?.rollback().await?;
        Ok(backend)
    }

    pub async fn schema(
        &self,
        tables: &[&str],
        indices: Option<&[&str]>,
    ) -> Result<SchemaSnapshot, QueryError> {
        let transaction = self.transaction().await?;
        let result = transaction.schema(tables, indices).await;
        transaction.rollback().await?;
        result
    }

    pub async fn transaction(&self) -> Result<PostgresTransaction, QueryError> {
        let (client, connection) = self.config.connect(NoTls).await.map_err(error)?;
        let driver = tokio::spawn(async move {
            let _ = connection.await;
        });
        let transaction = PostgresTransaction {
            client,
            driver,
            failed: false,
        };
        transaction
            .client
            .batch_execute("BEGIN ISOLATION LEVEL SERIALIZABLE")
            .await
            .map_err(error)?;
        Ok(transaction)
    }

    pub async fn validate_keys(&self, table: &str, keys: &[Row]) -> Result<(), QueryError> {
        let transaction = self.transaction().await?;
        transaction.validate_keys(table, keys).await?;
        transaction.rollback().await
    }

    pub async fn execute(
        &self,
        statements: Vec<Statement>,
        committing: &mut bool,
    ) -> Result<Vec<QueryResult>, QueryError> {
        let mut transaction = self.transaction().await?;
        let result = transaction.execute(statements).await?;
        *committing = true;
        transaction
            .commit()
            .await
            .map_err(QueryError::with_unknown_commit_outcome)?;
        *committing = false;
        Ok(result)
    }
}

pub struct PostgresTransaction {
    client: tokio_postgres::Client,
    driver: JoinHandle<()>,
    failed: bool,
}

impl Drop for PostgresTransaction {
    fn drop(&mut self) {
        // A dedicated connection makes cancellation and drop close the transaction, never reuse it.
        self.driver.abort();
    }
}

impl PostgresTransaction {
    pub fn begin_translation(&mut self) -> Result<(), QueryError> {
        if self.failed {
            return Err(QueryError::new(
                QueryErrorKind::Rejected,
                "PostgreSQL transaction is aborted",
            ));
        }
        self.failed = true;
        Ok(())
    }

    pub const fn finish_translation(&mut self) {
        self.failed = false;
    }

    pub async fn validate_keys(&self, table: &str, keys: &[Row]) -> Result<(), QueryError> {
        if self.failed {
            return Err(QueryError::new(
                QueryErrorKind::Rejected,
                "PostgreSQL transaction is aborted",
            ));
        }
        if keys.is_empty() {
            return Ok(());
        }
        let table = ident(table);
        let columns = self.client.query(
            "SELECT a.atttypid FROM pg_index i CROSS JOIN LATERAL unnest(i.indkey) WITH ORDINALITY k(attnum, position) JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = k.attnum WHERE i.indrelid = to_regclass($1) AND i.indisprimary ORDER BY k.position",
            &[&table],
        ).await.map_err(error)?;
        if columns.is_empty() {
            return Err(QueryError::new(
                QueryErrorKind::Validation,
                "PostgreSQL table or primary key does not exist",
            ));
        }
        let types = columns
            .iter()
            .map(|column| {
                let oid: u32 = column.get(0);
                Type::from_oid(oid).ok_or_else(|| unsupported("primary key type"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        for key in keys {
            parameters(&key.values, &types)?;
        }
        // PostgreSQL serializes writes; it has no retained CRDT concurrent values.
        Ok(())
    }

    pub async fn schema(
        &self,
        tables: &[&str],
        indices: Option<&[&str]>,
    ) -> Result<SchemaSnapshot, QueryError> {
        if self.failed {
            return Err(QueryError::new(
                QueryErrorKind::Rejected,
                "PostgreSQL transaction is aborted",
            ));
        }
        let table_names = self
            .client
            .query(
                "SELECT tablename FROM pg_tables WHERE schemaname = current_schema() ORDER BY tablename",
                &[],
            )
            .await
            .map_err(error)?
            .into_iter()
            .map(|row| row.get(0))
            .collect::<Vec<String>>();
        if !tables
            .iter()
            .all(|name| table_names.iter().any(|existing| existing == name))
        {
            return Ok(SchemaSnapshot {
                table_names,
                ..SchemaSnapshot::default()
            });
        }

        let mut table_schemas = Vec::with_capacity(tables.len());
        for table in tables {
            table_schemas.push(self.table_schema(table).await?);
        }
        let index_names: Vec<String> = if let Some(indices) = indices {
            indices.iter().map(|name| (*name).into()).collect()
        } else {
            let mut names = Vec::new();
            for table in tables {
                names.extend(self.index_names(table).await?);
            }
            names
        };
        let mut index_schemas = Vec::with_capacity(index_names.len());
        for index in index_names {
            index_schemas.push(self.index_schema(&index).await?);
        }
        Ok(SchemaSnapshot {
            table_names,
            tables: table_schemas,
            indices: index_schemas,
        })
    }

    async fn table_schema(&self, table: &str) -> Result<TableSchema, QueryError> {
        let relation = ident(table);
        let rows = self.client.query(
            "SELECT a.attname, a.atttypid, pg_get_expr(d.adbin, d.adrelid), EXISTS (SELECT 1 FROM pg_index i WHERE i.indrelid = a.attrelid AND i.indisprimary AND a.attnum = ANY(i.indkey)) FROM pg_attribute a LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum WHERE a.attrelid = to_regclass($1) AND a.attnum > 0 AND NOT a.attisdropped ORDER BY a.attnum",
            &[&relation],
        ).await.map_err(error)?;
        if rows.is_empty() {
            return Err(QueryError::new(
                QueryErrorKind::Validation,
                "PostgreSQL table does not exist",
            ));
        }
        let columns = rows
            .into_iter()
            .map(|row| {
                let name = row.get(0);
                let oid = row.get(1);
                let default = row.get(2);
                let primary_key = row.get(3);
                let r#type = value_type(oid)?;
                Ok(ColumnSchema {
                    name,
                    r#type,
                    default: default_value(default, r#type)?,
                    primary_key,
                })
            })
            .collect::<Result<Vec<_>, QueryError>>()?;
        Ok(TableSchema {
            name: table.into(),
            columns,
        })
    }

    async fn index_names(&self, table: &str) -> Result<Vec<String>, QueryError> {
        let relation = ident(table);
        let rows = self.client.query(
            "SELECT ic.relname FROM pg_index i JOIN pg_class ic ON ic.oid = i.indexrelid WHERE i.indrelid = to_regclass($1) AND ic.relnamespace = (SELECT oid FROM pg_namespace WHERE nspname = current_schema()) ORDER BY ic.relname",
            &[&relation],
        ).await.map_err(error)?;
        Ok(rows.into_iter().map(|row| row.get(0)).collect())
    }

    async fn index_schema(&self, index: &str) -> Result<IndexSchema, QueryError> {
        let rows = self.client.query(
            "SELECT t.relname, i.indisunique, CASE WHEN k.attnum > 0 THEN (SELECT count(*) FROM pg_attribute a WHERE a.attrelid = i.indrelid AND a.attnum > 0 AND a.attnum < k.attnum AND NOT a.attisdropped) END FROM pg_index i JOIN pg_class ic ON ic.oid = i.indexrelid JOIN pg_class t ON t.oid = i.indrelid CROSS JOIN LATERAL unnest(i.indkey) WITH ORDINALITY k(attnum, position) WHERE ic.relname = $1 AND ic.relnamespace = (SELECT oid FROM pg_namespace WHERE nspname = current_schema()) ORDER BY k.position",
            &[&index],
        ).await.map_err(error)?;
        let Some(first) = rows.first() else {
            return Err(QueryError::new(
                QueryErrorKind::Validation,
                "PostgreSQL index does not exist",
            ));
        };
        let table_name = first.get(0);
        let unique = first.get(1);
        let column_indices = rows
            .into_iter()
            .map(|row| {
                let position: Option<i64> = row.get(2);
                position
                    .map(|position| {
                        u32::try_from(position).expect("PostgreSQL column position fits u32")
                    })
                    .ok_or_else(|| unsupported("expression and system-column indexes"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(IndexSchema {
            name: index.into(),
            table_name,
            column_indices,
            unique,
        })
    }

    pub async fn execute(
        &mut self,
        statements: Vec<Statement>,
    ) -> Result<Vec<QueryResult>, QueryError> {
        if self.failed {
            return Err(QueryError::new(
                QueryErrorKind::Rejected,
                "PostgreSQL transaction is aborted",
            ));
        }
        // Mark failed before await so cancellation cannot leave a committable partial batch.
        self.failed = true;
        let mut results = Vec::with_capacity(statements.len());
        for statement in statements {
            let compiled = PostgresStatement::translate(&statement)?;
            let prepared = self.client.prepare(&compiled.sql).await.map_err(error)?;
            for column in prepared.columns() {
                value_type(column.type_().oid())?;
            }
            let params = parameters(&compiled.params, prepared.params())?;
            let refs = params
                .iter()
                .map(|value| value.as_ref() as &(dyn ToSql + Sync))
                .collect::<Vec<_>>();
            let rows = self.client.query(&prepared, &refs).await.map_err(error)?;
            let columns = prepared
                .columns()
                .iter()
                .map(|column| QueryResultColumn {
                    name: column.name().into(),
                    source_table: None,
                    source_column: None,
                })
                .collect();
            let rows = rows.iter().map(decode_row).collect::<Result<Vec<_>, _>>()?;
            results.push(QueryResult::new_with_columns(rows, columns));
        }
        self.failed = false;
        Ok(results)
    }

    pub async fn commit(self) -> Result<(), QueryError> {
        if self.failed {
            return Err(QueryError::new(
                QueryErrorKind::Rejected,
                "PostgreSQL transaction is aborted",
            ));
        }
        self.client.batch_execute("COMMIT").await.map_err(error)
    }

    pub async fn rollback(self) -> Result<(), QueryError> {
        self.client.batch_execute("ROLLBACK").await.map_err(error)
    }
}

fn value_type(oid: u32) -> Result<ValueType, QueryError> {
    match Type::from_oid(oid) {
        Some(Type::UUID) => Ok(ValueType::Uuid),
        Some(Type::BOOL) => Ok(ValueType::Bool),
        Some(Type::INT2 | Type::INT4 | Type::INT8) => Ok(ValueType::Integer),
        Some(Type::FLOAT4 | Type::FLOAT8) => Ok(ValueType::Float),
        Some(Type::TEXT | Type::VARCHAR | Type::BPCHAR) => Ok(ValueType::Text),
        Some(Type::JSON | Type::JSONB) => Ok(ValueType::Json),
        Some(Type::BYTEA) => Ok(ValueType::Blob),
        _ => Err(unsupported("column type")),
    }
}

fn default_value(sql: Option<String>, kind: ValueType) -> Result<Value, QueryError> {
    let Some(sql) = sql else {
        return Ok(Value::Null);
    };
    let quoted = sql
        .strip_prefix('\'')
        .and_then(|rest| rest.rsplit_once('\''));
    let literal = quoted.map_or(sql.as_str(), |(literal, _)| literal);
    match kind {
        ValueType::Integer => literal
            .parse::<i64>()
            .map(Value::Integer)
            .map_err(|_error| unsupported("integer column default")),
        ValueType::Float => literal
            .parse::<f64>()
            .map(Value::Float)
            .map_err(|_error| unsupported("floating-point column default")),
        ValueType::Bool => match literal {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            _ => Err(unsupported("Boolean column default")),
        },
        ValueType::Text
            if quoted.is_some_and(|(_, cast)| {
                matches!(cast, "::text" | "::character varying" | "::bpchar")
                    && literal.split("''").all(|part| !part.contains('\''))
            }) =>
        {
            Ok(Value::Text(literal.replace("''", "'")))
        }
        _ => Err(unsupported("column default")),
    }
}

type Parameter = Box<dyn ToSql + Sync + Send>;

fn parameters(values: &[Value], types: &[Type]) -> Result<Vec<Parameter>, QueryError> {
    if values.len() != types.len() {
        return Err(QueryError::new(
            QueryErrorKind::Validation,
            "PostgreSQL parameter count mismatch",
        ));
    }
    values
        .iter()
        .zip(types)
        .map(|(value, kind)| parameter(value, kind))
        .collect()
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "PostgreSQL FLOAT4 parameters require f32 values"
)]
fn parameter(value: &Value, kind: &Type) -> Result<Parameter, QueryError> {
    value_type(kind.oid())?;
    let invalid = || {
        QueryError::new(
            QueryErrorKind::Validation,
            format!("incompatible PostgreSQL parameter type: {kind}"),
        )
    };
    if *value == Value::Null {
        return Ok(match *kind {
            Type::BOOL => Box::new(None::<bool>),
            Type::INT2 => Box::new(None::<i16>),
            Type::INT4 => Box::new(None::<i32>),
            Type::INT8 => Box::new(None::<i64>),
            Type::FLOAT4 => Box::new(None::<f32>),
            Type::FLOAT8 => Box::new(None::<f64>),
            Type::UUID => Box::new(None::<uuid::Uuid>),
            Type::BYTEA => Box::new(None::<Vec<u8>>),
            Type::JSON | Type::JSONB => Box::new(None::<serde_json::Value>),
            Type::TEXT | Type::VARCHAR | Type::BPCHAR => Box::new(None::<String>),
            _ => return Err(invalid()),
        });
    }
    match (value, kind) {
        (Value::Integer(value), &Type::INT8) => Ok(Box::new(*value)),
        (Value::Integer(value), &Type::INT4) => {
            Ok(Box::new(i32::try_from(*value).map_err(|_error| invalid())?))
        }
        (Value::Integer(value), &Type::INT2) => {
            Ok(Box::new(i16::try_from(*value).map_err(|_error| invalid())?))
        }
        (Value::Bool(value), &Type::BOOL) => Ok(Box::new(*value)),
        (Value::Bool(value), &Type::INT8) => Ok(Box::new(i64::from(*value))),
        (Value::Integer(value), &Type::BOOL) if *value == 0 || *value == 1 => {
            Ok(Box::new(*value == 1))
        }
        (Value::Float(value), &Type::FLOAT8) => Ok(Box::new(*value)),
        (Value::Float(value), &Type::FLOAT4) => Ok(Box::new(*value as f32)),
        (Value::Uuid(value), &Type::UUID) => Ok(Box::new(*value)),
        (Value::Text(value), &Type::UUID) => Ok(Box::new(
            uuid::Uuid::parse_str(value).map_err(|_error| invalid())?,
        )),
        (Value::Uuid(value), &Type::TEXT) => Ok(Box::new(value.to_string())),
        (Value::Text(value), &Type::TEXT | &Type::VARCHAR | &Type::BPCHAR) => {
            Ok(Box::new(value.clone()))
        }
        (Value::Blob(value), &Type::BYTEA) => Ok(Box::new(value.clone())),
        (Value::Json(value), &Type::JSON | &Type::JSONB) => Ok(Box::new(
            serde_json::from_str::<serde_json::Value>(&value.to_string())
                .map_err(|_error| invalid())?,
        )),
        _ => Err(invalid()),
    }
}

fn decode_row(row: &tokio_postgres::Row) -> Result<Row, QueryError> {
    let mut values = Vec::with_capacity(row.len());
    for (index, column) in row.columns().iter().enumerate() {
        macro_rules! decode {
            ($type:ty, $convert:expr) => {
                row.try_get::<_, Option<$type>>(index)
                    .map_err(error)?
                    .map($convert)
                    .unwrap_or(Value::Null)
            };
        }
        values.push(match *column.type_() {
            Type::BOOL => decode!(bool, Value::Bool),
            Type::INT2 => decode!(i16, |v| Value::Integer(i64::from(v))),
            Type::INT4 => decode!(i32, |v| Value::Integer(i64::from(v))),
            Type::INT8 => decode!(i64, Value::Integer),
            Type::FLOAT4 => decode!(f32, |v| Value::Float(f64::from(v))),
            Type::FLOAT8 => decode!(f64, Value::Float),
            Type::UUID => decode!(uuid::Uuid, Value::Uuid),
            Type::TEXT | Type::VARCHAR | Type::BPCHAR => decode!(String, Value::Text),
            Type::BYTEA => decode!(Vec<u8>, Value::Blob),
            Type::JSON | Type::JSONB => decode!(serde_json::Value, |v| Value::Json(v.into())),
            _ => return Err(unsupported("result type")),
        });
    }
    Ok(Row::new(values))
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "map_err supplies owned PostgreSQL errors"
)]
fn error(error: tokio_postgres::Error) -> QueryError {
    let kind = match error.code() {
        Some(&SqlState::FEATURE_NOT_SUPPORTED) => QueryErrorKind::Unsupported,
        Some(_) => QueryErrorKind::Rejected,
        None => QueryErrorKind::Transport,
    };
    QueryError::new(kind, error.to_string())
}
