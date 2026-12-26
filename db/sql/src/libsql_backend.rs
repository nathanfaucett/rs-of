use std::{
    path::{Path, absolute},
    sync::Arc,
};

use libsql::{Builder, Database, Transaction, params_from_iter};
use query::{QueryError, QueryErrorKind, QueryResult, QueryResultColumn, Statement};
use schema::SchemaSnapshot;
use tokio::{runtime::Handle, task::spawn_blocking};
use value::{Row, Value};

use crate::libsql_schema;
use crate::sql_statement::{CompiledStatement, Dialect};

#[derive(Clone)]
pub struct LibsqlBackend {
    database: Arc<Database>,
    local: bool,
}

impl LibsqlBackend {
    pub async fn open(path: &Path) -> Result<Self, QueryError> {
        // Absolute paths have no SQLite URI or in-memory interpretation.
        let path = absolute(path).map_err(|_source| {
            QueryError::new(QueryErrorKind::Validation, "invalid libSQL path")
        })?;
        let path = path
            .to_str()
            .ok_or_else(|| unsupported("non-UTF-8 paths"))?;
        let database = Builder::new_local(path)
            .build()
            .await
            .map_err(|source| error(&source))?;
        let backend = Self {
            database: Arc::new(database),
            local: true,
        };
        let database = Arc::clone(&backend.database);
        dispatch(true, async move {
            let connection = database.connect().map_err(|source| error(&source))?;
            // Decode the catalog before setting any file options.
            connection
                .query("SELECT name FROM sqlite_schema LIMIT 1", ())
                .await
                .map_err(|source| error(&source))?
                .next()
                .await
                .map_err(|source| error(&source))?;
            let mut rows = connection
                .query("PRAGMA journal_mode = WAL", ())
                .await
                .map_err(|source| error(&source))?;
            let mode = rows
                .next()
                .await
                .map_err(|source| error(&source))?
                .ok_or_else(wal_required)?;
            if !mode
                .get::<String>(0)
                .map_err(|source| error(&source))?
                .eq_ignore_ascii_case("wal")
            {
                return Err(wal_required());
            }
            Ok(())
        })
        .await?;
        Ok(backend)
    }

    pub async fn connect(url: &str, token: &str) -> Result<Self, QueryError> {
        let url = url::Url::parse(url)
            .map_err(|_source| QueryError::new(QueryErrorKind::Validation, "invalid libSQL URL"))?;
        let allowed = match url.scheme() {
            "https" => true,
            "http" => token.is_empty() && matches!(url.host_str(), Some("127.0.0.1" | "[::1]")),
            _ => false,
        };
        if !allowed
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(unsupported("endpoint URL"));
        }
        let database = Builder::new_remote(url.into(), token.into())
            .build()
            .await
            .map_err(|source| error(&source))?;
        let backend = Self {
            database: Arc::new(database),
            local: false,
        };
        backend.transaction().await?.rollback().await?;
        Ok(backend)
    }

    pub async fn transaction(&self) -> Result<LibsqlTransaction, QueryError> {
        let database = Arc::clone(&self.database);
        let transaction = dispatch(self.local, async move {
            let connection = database.connect().map_err(|source| error(&source))?;
            let transaction = connection
                .transaction()
                .await
                .map_err(|source| error(&source))?;
            // BEGIN is deferred. Read the catalog to pin a snapshot before returning.
            transaction
                .query("SELECT name FROM sqlite_schema LIMIT 1", ())
                .await
                .map_err(|source| error(&source))?
                .next()
                .await
                .map_err(|source| error(&source))?;
            Ok(transaction)
        })
        .await?;
        Ok(LibsqlTransaction {
            transaction: Some(transaction),
            local: self.local,
            failed: false,
        })
    }

    pub async fn schema(
        &self,
        tables: &[&str],
        indices: Option<&[&str]>,
    ) -> Result<SchemaSnapshot, QueryError> {
        let mut transaction = self.transaction().await?;
        let result = transaction.schema(tables, indices).await?;
        transaction.rollback().await?;
        Ok(result)
    }

    pub async fn execute(
        &self,
        statements: Vec<Statement>,
        committing: &mut bool,
    ) -> Result<Vec<QueryResult>, QueryError> {
        let mut transaction = self.transaction().await?;
        let result = transaction.execute(statements).await?;
        *committing = true;
        transaction.commit().await?;
        *committing = false;
        Ok(result)
    }
}

pub struct LibsqlTransaction {
    transaction: Option<Transaction>,
    local: bool,
    failed: bool,
}

impl LibsqlTransaction {
    pub fn begin_translation(&mut self) -> Result<(), QueryError> {
        self.check_active()?;
        self.failed = true;
        Ok(())
    }

    pub const fn finish_translation(&mut self) {
        self.failed = false;
    }

    fn check_active(&self) -> Result<(), QueryError> {
        if self.failed || self.transaction.is_none() {
            return Err(aborted());
        }
        Ok(())
    }

    pub async fn schema(
        &mut self,
        tables: &[&str],
        indices: Option<&[&str]>,
    ) -> Result<SchemaSnapshot, QueryError> {
        self.check_active()?;
        let tx = self.transaction.take().ok_or_else(aborted)?;
        let tables = tables
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>();
        let indices = indices.map(|names| names.iter().map(|name| (*name).to_owned()).collect());
        let (tx, result) = dispatch(self.local, async move {
            let result = libsql_schema::snapshot(&tx, &tables, indices).await?;
            Ok((tx, result))
        })
        .await?;
        self.transaction = Some(tx);
        Ok(result)
    }

    pub async fn execute(
        &mut self,
        statements: Vec<Statement>,
    ) -> Result<Vec<QueryResult>, QueryError> {
        self.check_active()?;
        let tx = self.transaction.take().ok_or_else(aborted)?;
        let (tx, results) = dispatch(self.local, async move {
            let mut results = Vec::with_capacity(statements.len());
            for statement in statements {
                let compiled = CompiledStatement::translate(&statement, Dialect::Libsql)?;
                let params = compiled
                    .params
                    .into_iter()
                    .map(parameter)
                    .collect::<Result<Vec<_>, _>>()?;
                let mut rows = tx
                    .query(&compiled.sql, params_from_iter(params))
                    .await
                    .map_err(|source| error(&source))?;
                let columns = (0..rows.column_count())
                    .map(|index| {
                        let name = rows.column_name(index).ok_or_else(|| {
                            QueryError::new(QueryErrorKind::Protocol, "missing libSQL column name")
                        })?;
                        Ok(QueryResultColumn {
                            name: name.into(),
                            source_table: None,
                            source_column: None,
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let mut result = Vec::new();
                while let Some(row) = rows.next().await.map_err(|source| error(&source))? {
                    let values = (0..rows.column_count())
                        .map(|index| {
                            row.get_value(index)
                                .map(decode)
                                .map_err(|source| error(&source))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    result.push(Row::new(values));
                }
                results.push(QueryResult::new_with_columns(result, columns));
            }
            Ok((tx, results))
        })
        .await?;
        self.transaction = Some(tx);
        Ok(results)
    }

    pub async fn commit(self) -> Result<(), QueryError> {
        self.check_active()?;
        let tx = self.transaction.ok_or_else(aborted)?;
        let local = self.local;
        dispatch(local, async move {
            if local {
                tx.commit().await.map_err(|source| error(&source))
            } else {
                // Require the server's COMMIT result. The SDK's commit helper can skip a
                // missing baton and report success without sending COMMIT.
                tx.execute("COMMIT", ())
                    .await
                    .map_err(|source| error(&source))?;
                Ok(())
            }
        })
        .await
        .map_err(|error| match error.kind {
            QueryErrorKind::Rejected => error,
            _ => error.with_unknown_commit_outcome(),
        })
    }

    pub async fn rollback(self) -> Result<(), QueryError> {
        if let Some(tx) = self.transaction {
            return dispatch(self.local, async move {
                tx.rollback().await.map_err(|source| error(&source))
            })
            .await;
        }
        // A failed or cancelled operation has dropped or retained exclusive ownership of
        // the backend transaction for cleanup. No commit can follow.
        Ok(())
    }
}

async fn dispatch<T: Send + 'static>(
    local: bool,
    operation: impl Future<Output = Result<T, QueryError>> + Send + 'static,
) -> Result<T, QueryError> {
    if local {
        let runtime = Handle::current();
        let worker = spawn_blocking(move || runtime.block_on(operation));
        return worker.await.map_err(|_source| {
            QueryError::new(QueryErrorKind::Internal, "libSQL worker failed")
        })?;
    }
    operation.await
}

fn parameter(value: Value) -> Result<libsql::Value, QueryError> {
    Ok(match value {
        Value::Null => libsql::Value::Null,
        Value::Integer(value) => libsql::Value::Integer(value),
        Value::Float(value) if value.is_finite() => libsql::Value::Real(value),
        Value::Text(value) => libsql::Value::Text(value),
        Value::Blob(value) => libsql::Value::Blob(value),
        _ => return Err(unsupported("parameter type")),
    })
}

fn decode(value: libsql::Value) -> Value {
    match value {
        libsql::Value::Null => Value::Null,
        libsql::Value::Integer(value) => Value::Integer(value),
        libsql::Value::Real(value) => Value::Float(value),
        libsql::Value::Text(value) => Value::Text(value),
        libsql::Value::Blob(value) => Value::Blob(value),
    }
}

fn wal_required() -> QueryError {
    QueryError::new(QueryErrorKind::Storage, "libSQL requires WAL mode")
}

fn aborted() -> QueryError {
    QueryError::new(QueryErrorKind::Rejected, "libSQL transaction is aborted")
}

pub fn unsupported(operation: &str) -> QueryError {
    QueryError::new(
        QueryErrorKind::Unsupported,
        format!("libSQL does not support ofdb {operation}"),
    )
}

pub fn error(error: &libsql::Error) -> QueryError {
    let kind = match error {
        libsql::Error::SqliteFailure(code, _) | libsql::Error::RemoteSqliteFailure(_, code, _) => {
            // SQLite stores the primary result code in the low byte.
            match *code & 0xff {
                1 | 20 | 25 => QueryErrorKind::Validation,
                5 | 6 | 19 => QueryErrorKind::Rejected,
                11 | 26 => QueryErrorKind::Protocol,
                _ => QueryErrorKind::Storage,
            }
        }
        libsql::Error::ConnectionFailed(_) | libsql::Error::InvalidTlsConfiguration(_) => {
            QueryErrorKind::Transport
        }
        libsql::Error::Sqlite3UnsupportedStatement => QueryErrorKind::Unsupported,
        libsql::Error::Hrana(_) => QueryErrorKind::Protocol,
        _ => QueryErrorKind::Storage,
    };
    // Backend errors can include the endpoint, token, SQL, or user data.
    QueryError::new(kind, "libSQL operation failed")
}
