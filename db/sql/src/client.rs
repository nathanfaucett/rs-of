#[cfg(feature = "postgres")]
use core::slice::from_ref;
#[cfg(feature = "libsql")]
use std::path::Path;
#[cfg(all(unix, feature = "remote"))]
use std::path::PathBuf;
use std::{fmt, time::Duration};

#[cfg(any(
    feature = "redb",
    feature = "in-memory",
    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
))]
use crate::database::EmbeddedTransaction;
#[cfg(feature = "postgres")]
use crate::{
    postgres::{PostgresBackend, PostgresTransaction},
    postgres_statement::unsupported,
};
#[cfg(feature = "remote")]
use client::Client as SqlClient;
use query::{QueryError, QueryErrorKind, QueryParams, QueryResult, Statement, Translator};
#[cfg(feature = "remote")]
use tokio::sync::Mutex;
use value::{FromRow, Row, Value};

#[cfg(feature = "libsql")]
use crate::libsql_backend::{LibsqlBackend, LibsqlTransaction, unsupported as libsql_unsupported};

/// A query client for embedded or remote databases.
///
/// Use [`Client::transaction`] for a transaction on either backend. A configured deadline
/// uses browser timers on Wasm and requires a Tokio time runtime on native targets.
/// Without a deadline, embedded queries do not need a Tokio runtime. A timeout does not guarantee rollback.
///
/// `Database` is not a query or transaction handle:
/// ```compile_fail
/// fn no_database_query(database: &ofdb_sql::Database) {
///     let _ = database.execute(Vec::new());
///     let _ = database.transaction();
/// }
/// ```
///
/// It does not expose hosting or sync:
/// ```compile_fail
/// fn no_control(client: &ofdb_sql::Client) {
///     let _ = client.serve_tcp;
///     let _ = client.synchronize;
/// }
/// ```
///
/// It has no public database accessor:
/// ```compile_fail
/// fn no_database(client: &ofdb_sql::Client) {
///     let _ = client.database();
/// }
/// ```
#[derive(Clone)]
pub struct Client {
    backend: Backend,
    pub(crate) request_deadline: Option<Duration>,
}

#[derive(Clone)]
enum Backend {
    #[cfg(any(
        feature = "redb",
        feature = "in-memory",
        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
    ))]
    Embedded(crate::Database),
    #[cfg(feature = "remote")]
    Remote(SqlClient),
    #[cfg(feature = "postgres")]
    Postgres(PostgresBackend),
    #[cfg(feature = "libsql")]
    Libsql(LibsqlBackend),
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field(
                "backend",
                &match self.backend {
                    #[cfg(any(
                        feature = "redb",
                        feature = "in-memory",
                        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                    ))]
                    Backend::Embedded(_) => "Embedded",
                    #[cfg(feature = "remote")]
                    Backend::Remote(_) => "Remote",
                    #[cfg(feature = "postgres")]
                    Backend::Postgres(_) => "Postgres",
                    #[cfg(feature = "libsql")]
                    Backend::Libsql(_) => "Libsql",
                },
            )
            .field("request_deadline", &self.request_deadline)
            .finish()
    }
}

/// A SQL transaction created by [`Client::transaction`].
///
/// Dropping an uncommitted remote transaction closes its stream and rolls it back on the server.
#[derive(Debug)]
pub struct Transaction {
    backend: TransactionBackend,
    pub(crate) request_deadline: Option<Duration>,
    /// Set while `migrate` runs. A failed or cancelled call leaves it set.
    pub(crate) migration_incomplete: bool,
}

enum TransactionBackend {
    #[cfg(any(
        feature = "redb",
        feature = "in-memory",
        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
    ))]
    Embedded(EmbeddedTransaction),
    #[cfg(feature = "remote")]
    Remote(Box<Mutex<client::Transaction>>),
    #[cfg(feature = "postgres")]
    Postgres(PostgresTransaction),
    #[cfg(feature = "libsql")]
    Libsql(LibsqlTransaction),
}

impl fmt::Debug for TransactionBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(any(
                feature = "redb",
                feature = "in-memory",
                all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
            ))]
            Self::Embedded(_) => f.debug_tuple("Embedded").field(&"...").finish(),
            #[cfg(feature = "remote")]
            Self::Remote(_) => f.debug_tuple("Remote").field(&"...").finish(),
            #[cfg(feature = "postgres")]
            Self::Postgres(_) => f.debug_tuple("Postgres").field(&"...").finish(),
            #[cfg(feature = "libsql")]
            Self::Libsql(_) => f.debug_tuple("Libsql").field(&"...").finish(),
        }
    }
}

impl Transaction {
    /// Sets one cumulative native key/value read budget, including catalog reads and repeated scans.
    /// Admission precedes owned native read allocation. This is not a decoded-memory or CPU budget;
    /// callers must also exclude query shapes that amplify data (joins/computed projections).
    /// Remote and non-native backends reject this operation without executing queries.
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported backends, invalid limits, or execution failure.
    pub async fn set_read_limits(
        &mut self,
        entries: usize,
        bytes: usize,
    ) -> Result<(), QueryError> {
        let _ = (entries, bytes);
        Self::run(self.request_deadline, async {
            match &mut self.backend {
                #[cfg(any(
                    feature = "redb",
                    feature = "in-memory",
                    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                ))]
                TransactionBackend::Embedded(transaction) => {
                    transaction.set_read_limits(entries, bytes).await
                }
                #[cfg(feature = "postgres")]
                TransactionBackend::Postgres(_) => Err(unsupported("native read limits")),
                #[cfg(feature = "libsql")]
                TransactionBackend::Libsql(_) => Err(libsql_unsupported("native read limits")),
                #[cfg(feature = "remote")]
                TransactionBackend::Remote(_) => Err(QueryError::new(
                    QueryErrorKind::Unsupported,
                    "native read limits",
                )),
            }
        })
        .await
    }

    /// Inspects conflicts in this transaction's snapshot, including local writes.
    /// Aborted transactions fail on either backend.
    ///
    /// # Errors
    ///
    /// Returns an error for storage, transport, or validation failure.
    #[inline(never)]
    pub fn row_conflicts<'a>(
        &'a mut self,
        table: &'a str,
        key: &'a Row,
    ) -> impl Future<Output = Result<Vec<String>, QueryError>> + platform::MaybeSend + 'a {
        Box::pin(async move {
            #[cfg(not(any(
                feature = "redb",
                feature = "in-memory",
                all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
            )))]
            let _ = (table, key);
            Self::run(self.request_deadline, async {
                match &mut self.backend {
                    #[cfg(any(
                        feature = "redb",
                        feature = "in-memory",
                        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                    ))]
                    TransactionBackend::Embedded(transaction) => {
                        transaction.row_conflicts(table, key).await
                    }
                    #[cfg(feature = "postgres")]
                    TransactionBackend::Postgres(transaction) => {
                        transaction.validate_keys(table, from_ref(key)).await?;
                        Ok(Vec::new())
                    }
                    #[cfg(feature = "libsql")]
                    TransactionBackend::Libsql(_) => {
                        Err(libsql_unsupported("CRDT conflict inspection"))
                    }
                    #[cfg(feature = "remote")]
                    TransactionBackend::Remote(transaction) => {
                        transaction.lock().await.row_conflicts(table, key).await
                    }
                }
            })
            .await
        }) as platform::BoxFuture<'a, _>
    }

    /// Returns concurrent values from this transaction's snapshot.
    /// Aborted transactions fail on either backend.
    ///
    /// # Errors
    ///
    /// Returns an error for storage, transport, or validation failure.
    #[inline(never)]
    pub fn row_conflict_values<'a>(
        &'a self,
        table: &'a str,
        key: &'a Row,
    ) -> impl Future<Output = Result<Vec<(String, Vec<Value>)>, QueryError>> + platform::MaybeSend + 'a
    {
        Box::pin(async move {
            #[cfg(not(any(
                feature = "redb",
                feature = "in-memory",
                all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
            )))]
            let _ = (table, key);
            Self::run(self.request_deadline, async {
                match &self.backend {
                    #[cfg(any(
                        feature = "redb",
                        feature = "in-memory",
                        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                    ))]
                    TransactionBackend::Embedded(transaction) => {
                        transaction.row_conflict_values(table, key).await
                    }
                    #[cfg(feature = "postgres")]
                    TransactionBackend::Postgres(transaction) => {
                        transaction.validate_keys(table, from_ref(key)).await?;
                        Ok(Vec::new())
                    }
                    #[cfg(feature = "libsql")]
                    TransactionBackend::Libsql(_) => {
                        Err(libsql_unsupported("CRDT conflict inspection"))
                    }
                    #[cfg(feature = "remote")]
                    TransactionBackend::Remote(transaction) => {
                        transaction
                            .lock()
                            .await
                            .row_conflict_values(table, key)
                            .await
                    }
                }
            })
            .await
        }) as platform::BoxFuture<'a, _>
    }

    #[allow(
        clippy::map_err_ignore,
        reason = "an elapsed deadline has one stable timeout error"
    )]
    pub(crate) async fn run<F, T>(deadline: Option<Duration>, operation: F) -> Result<T, QueryError>
    where
        F: Future<Output = Result<T, QueryError>>,
    {
        match deadline {
            Some(deadline) => platform::timeout(deadline, operation).await.map_err(|_| {
                QueryError::new(QueryErrorKind::Timeout, "request deadline exceeded")
            })?,
            None => operation.await,
        }
    }

    async fn execute_untimed(
        &mut self,
        statements: Vec<Statement>,
    ) -> Result<Vec<QueryResult>, QueryError> {
        if statements.is_empty() {
            return Err(QueryError::new(
                QueryErrorKind::Validation,
                "statement batch must not be empty",
            ));
        }
        match &mut self.backend {
            #[cfg(any(
                feature = "redb",
                feature = "in-memory",
                all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
            ))]
            TransactionBackend::Embedded(transaction) => transaction.execute(statements).await,
            #[cfg(feature = "postgres")]
            TransactionBackend::Postgres(transaction) => transaction.execute(statements).await,
            #[cfg(feature = "libsql")]
            TransactionBackend::Libsql(transaction) => transaction.execute(statements).await,
            #[cfg(feature = "remote")]
            TransactionBackend::Remote(transaction) => {
                transaction.get_mut().execute(statements).await
            }
        }
    }

    /// Executes statements in this transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for execution, transport, or transaction failure.
    pub async fn execute(
        &mut self,
        statements: Vec<Statement>,
    ) -> Result<Vec<QueryResult>, QueryError> {
        Self::run(self.request_deadline, self.execute_untimed(statements)).await
    }

    async fn execute_translated<F>(
        &mut self,
        translation: F,
    ) -> Result<Vec<QueryResult>, QueryError>
    where
        F: Future<Output = Result<Vec<Statement>, QueryError>>,
    {
        let translation = async {
            let statements = translation.await?;
            if statements.is_empty() {
                return Err(QueryError::new(
                    QueryErrorKind::Validation,
                    "statement batch must not be empty",
                ));
            }
            Ok(statements)
        };
        match &mut self.backend {
            #[cfg(any(
                feature = "redb",
                feature = "in-memory",
                all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
            ))]
            TransactionBackend::Embedded(transaction) => {
                transaction.execute_translated(translation).await
            }
            #[cfg(feature = "postgres")]
            TransactionBackend::Postgres(transaction) => {
                transaction.begin_translation()?;
                let statements = translation.await?;
                transaction.finish_translation();
                transaction.execute(statements).await
            }
            #[cfg(feature = "libsql")]
            TransactionBackend::Libsql(transaction) => {
                transaction.begin_translation()?;
                let statements = translation.await?;
                transaction.finish_translation();
                transaction.execute(statements).await
            }
            #[cfg(feature = "remote")]
            TransactionBackend::Remote(transaction) => {
                transaction.get_mut().execute(translation.await?).await
            }
        }
    }

    /// Translates and executes one SQL string in this transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for translation, execution, or transport failure.
    pub async fn translate_and_execute<T: Translator + platform::MaybeSync>(
        &mut self,
        query: &str,
        translator: &T,
    ) -> Result<Vec<QueryResult>, QueryError> {
        Self::run(self.request_deadline, async {
            let translation = async {
                translator.translate(query).await.map_err(|error| {
                    QueryError::new(
                        QueryErrorKind::Validation,
                        format!("Translate error: {error}"),
                    )
                })
            };
            self.execute_translated(translation).await
        })
        .await
    }

    /// Translates and executes one parameterized SQL string in this transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for translation, execution, or transport failure.
    pub async fn translate_and_execute_with_params<T: Translator + platform::MaybeSync>(
        &mut self,
        query: &str,
        params: Option<&QueryParams>,
        translator: &T,
    ) -> Result<Vec<QueryResult>, QueryError> {
        Self::run(self.request_deadline, async {
            let translation = async {
                translator
                    .translate_with_params(query, params)
                    .await
                    .map_err(|error| {
                        QueryError::new(
                            QueryErrorKind::Validation,
                            format!("Translate error: {error}"),
                        )
                    })
            };
            self.execute_translated(translation).await
        })
        .await
    }

    #[cfg(feature = "sql")]
    /// Executes SQL text in this transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for translation, execution, or transport failure.
    pub async fn execute_sql(
        &mut self,
        sql: &str,
        params: Option<&QueryParams>,
    ) -> Result<Vec<QueryResult>, QueryError> {
        self.translate_and_execute_with_params(sql, params, &sql_translator::SqlTranslator)
            .await
    }

    #[cfg(all(feature = "libsql", feature = "sql"))]
    pub(crate) const fn is_libsql(&self) -> bool {
        matches!(self.backend, TransactionBackend::Libsql(_))
    }

    #[cfg(all(feature = "postgres", feature = "sql"))]
    pub(crate) const fn is_postgres(&self) -> bool {
        matches!(self.backend, TransactionBackend::Postgres(_))
    }

    #[cfg(all(any(feature = "postgres", feature = "libsql"), feature = "sql"))]
    pub(crate) async fn adapter_table_schema(
        &mut self,
        table: &str,
    ) -> Result<Option<schema::SchemaSnapshot>, QueryError> {
        match &mut self.backend {
            #[cfg(feature = "postgres")]
            TransactionBackend::Postgres(transaction) => Self::run(
                self.request_deadline,
                transaction.schema(&[table], Some(&[])),
            )
            .await
            .map(Some),
            #[cfg(feature = "libsql")]
            TransactionBackend::Libsql(transaction) => Self::run(
                self.request_deadline,
                transaction.schema(&[table], Some(&[])),
            )
            .await
            .map(Some),
            #[allow(
                unreachable_patterns,
                reason = "backend variants depend on enabled features"
            )]
            _ => Ok(None),
        }
    }

    /// Commits the transaction.
    ///
    /// # Errors
    ///
    /// Preserves the error kind and marks the durable outcome as unknown, except for
    /// `Conflict`, which proves that nothing was applied. Check committed state before
    /// retrying a mutation with an unknown outcome.
    /// After an incomplete `migrate`, returns `Rejected` and discards the transaction.
    pub async fn commit(self) -> Result<(), QueryError> {
        if self.migration_incomplete {
            return Err(QueryError::new(
                QueryErrorKind::Rejected,
                "transaction contains an incomplete migration",
            ));
        }
        let deadline = self.request_deadline;
        #[cfg(feature = "libsql")]
        let is_libsql = matches!(&self.backend, TransactionBackend::Libsql(_));
        #[cfg(not(feature = "libsql"))]
        let is_libsql = false;
        Self::run(deadline, async move {
            match self.backend {
                #[cfg(any(
                    feature = "redb",
                    feature = "in-memory",
                    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                ))]
                TransactionBackend::Embedded(transaction) => transaction.commit().await,
                #[cfg(feature = "postgres")]
                TransactionBackend::Postgres(transaction) => transaction.commit().await,
                #[cfg(feature = "libsql")]
                TransactionBackend::Libsql(transaction) => transaction.commit().await,
                #[cfg(feature = "remote")]
                TransactionBackend::Remote(transaction) => {
                    (*transaction).into_inner().commit().await
                }
            }
        })
        .await
        .map_err(|error| {
            if error.kind != QueryErrorKind::Conflict
                && (!is_libsql || error.kind == QueryErrorKind::Timeout)
            {
                error.with_unknown_commit_outcome()
            } else {
                error
            }
        })
    }

    /// Rolls back the transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for transport or rollback failure.
    pub async fn rollback(self) -> Result<(), QueryError> {
        let deadline = self.request_deadline;
        Self::run(deadline, async move {
            match self.backend {
                #[cfg(any(
                    feature = "redb",
                    feature = "in-memory",
                    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                ))]
                TransactionBackend::Embedded(transaction) => transaction.rollback().await,
                #[cfg(feature = "postgres")]
                TransactionBackend::Postgres(transaction) => transaction.rollback().await,
                #[cfg(feature = "libsql")]
                TransactionBackend::Libsql(transaction) => transaction.rollback().await,
                #[cfg(feature = "remote")]
                TransactionBackend::Remote(transaction) => {
                    (*transaction).into_inner().rollback().await
                }
            }
        })
        .await
    }
}

impl Client {
    /// Connects with explicit sslmode=disable. Use a Unix socket or trusted TLS tunnel.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid configuration or connection failure.
    #[cfg(feature = "postgres")]
    pub async fn connect_postgres(config: &str) -> Result<Self, QueryError> {
        Ok(Self {
            backend: Backend::Postgres(PostgresBackend::connect(config).await?),
            request_deadline: None,
        })
    }

    /// Opens a native libSQL file. Requires a Tokio runtime.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid path, incompatible file, or storage failure.
    #[cfg(feature = "libsql")]
    pub async fn open_libsql(path: impl AsRef<Path>) -> Result<Self, QueryError> {
        Ok(Self {
            backend: Backend::Libsql(LibsqlBackend::open(path.as_ref()).await?),
            request_deadline: None,
        })
    }

    /// Opens a Hrana HTTP connection. Use HTTPS or token-free loopback HTTP.
    ///
    /// # Errors
    ///
    /// Returns an error for an unsupported endpoint, protocol, or connection failure.
    #[cfg(feature = "libsql")]
    pub async fn connect_libsql(url: &str, token: &str) -> Result<Self, QueryError> {
        Ok(Self {
            backend: Backend::Libsql(LibsqlBackend::connect(url, token).await?),
            request_deadline: None,
        })
    }

    /// Reads exact table and index definitions from the current database.
    ///
    /// # Errors
    /// Returns an error for missing schemas, an unsupported backend, or storage failure.
    #[inline(never)]
    pub fn schema<'a>(
        &'a self,
        tables: &'a [&'a str],
        indices: Option<&'a [&'a str]>,
    ) -> impl Future<Output = Result<schema::SchemaSnapshot, QueryError>> + platform::MaybeSend + 'a
    {
        Box::pin(async move {
            self.run(async {
                match &self.backend {
                    #[cfg(any(
                        feature = "redb",
                        feature = "in-memory",
                        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                    ))]
                    Backend::Embedded(database) => database.query_schema(tables, indices).await,
                    #[cfg(feature = "postgres")]
                    Backend::Postgres(client) => client.schema(tables, indices).await,
                    #[cfg(feature = "libsql")]
                    Backend::Libsql(client) => client.schema(tables, indices).await,
                    #[cfg(feature = "remote")]
                    Backend::Remote(client) => client.schema(tables, indices).await,
                }
            })
            .await
        }) as platform::BoxFuture<'a, _>
    }

    /// Returns conflicted column names from one read snapshot.
    /// An empty result means no conflicts, not that the row exists or is authorized.
    #[inline(never)]
    pub fn row_conflicts<'a>(
        &'a self,
        table: &'a str,
        key: &'a Row,
    ) -> impl Future<Output = Result<Vec<String>, QueryError>> + platform::MaybeSend + 'a {
        Box::pin(async move {
            #[cfg(not(any(
                feature = "redb",
                feature = "in-memory",
                all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
            )))]
            let _ = (table, key);
            self.run(async {
                match &self.backend {
                    #[cfg(any(
                        feature = "redb",
                        feature = "in-memory",
                        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                    ))]
                    Backend::Embedded(database) => database.query_row_conflicts(table, key).await,
                    #[cfg(feature = "postgres")]
                    Backend::Postgres(client) => {
                        client.validate_keys(table, from_ref(key)).await?;
                        Ok(Vec::new())
                    }
                    #[cfg(feature = "libsql")]
                    Backend::Libsql(_) => Err(libsql_unsupported("CRDT conflict inspection")),
                    #[cfg(feature = "remote")]
                    Backend::Remote(client) => client.row_conflicts(table, key).await,
                }
            })
            .await
        }) as platform::BoxFuture<'a, _>
    }

    /// Returns conflicted column names for each key, in input order (including duplicates).
    /// Uses one fresh read snapshot and loads the table/field catalog once.
    /// Validation matches sequential `row_conflicts` calls in that snapshot: the first
    /// error fails the batch without partial results. Empty input inspects no catalog.
    /// Empty per-key results prove neither existence nor authorization; callers must
    /// still enforce their authorization and history checks.
    #[inline(never)]
    pub fn row_conflicts_batch<'a>(
        &'a self,
        table: &'a str,
        keys: &'a [Row],
    ) -> impl Future<Output = Result<Vec<Vec<String>>, QueryError>> + platform::MaybeSend + 'a {
        Box::pin(async move {
            #[cfg(not(any(
                feature = "redb",
                feature = "in-memory",
                all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
            )))]
            let _ = (table, keys);
            self.run(async {
                match &self.backend {
                    #[cfg(any(
                        feature = "redb",
                        feature = "in-memory",
                        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                    ))]
                    Backend::Embedded(database) => {
                        database.query_row_conflicts_batch(table, keys).await
                    }
                    #[cfg(feature = "postgres")]
                    Backend::Postgres(client) => {
                        client.validate_keys(table, keys).await?;
                        Ok(vec![Vec::new(); keys.len()])
                    }
                    #[cfg(feature = "libsql")]
                    Backend::Libsql(_) => Err(libsql_unsupported("CRDT conflict inspection")),
                    #[cfg(feature = "remote")]
                    Backend::Remote(client) => client.row_conflicts_batch(table, keys).await,
                }
            })
            .await
        }) as platform::BoxFuture<'a, _>
    }

    /// Returns all concurrent values for each conflicted column, not just its projection.
    /// Caller-owned security policy decides whether a conflict permits an operation.
    #[inline(never)]
    pub fn row_conflict_values<'a>(
        &'a self,
        table: &'a str,
        key: &'a Row,
    ) -> impl Future<Output = Result<Vec<(String, Vec<Value>)>, QueryError>> + platform::MaybeSend + 'a
    {
        Box::pin(async move {
            #[cfg(not(any(
                feature = "redb",
                feature = "in-memory",
                all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
            )))]
            let _ = (table, key);
            self.run(async {
                match &self.backend {
                    #[cfg(any(
                        feature = "redb",
                        feature = "in-memory",
                        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                    ))]
                    Backend::Embedded(database) => {
                        database.query_row_conflict_values(table, key).await
                    }
                    #[cfg(feature = "postgres")]
                    Backend::Postgres(client) => {
                        client.validate_keys(table, from_ref(key)).await?;
                        Ok(Vec::new())
                    }
                    #[cfg(feature = "libsql")]
                    Backend::Libsql(_) => Err(libsql_unsupported("CRDT conflict inspection")),
                    #[cfg(feature = "remote")]
                    Backend::Remote(client) => client.row_conflict_values(table, key).await,
                }
            })
            .await
        }) as platform::BoxFuture<'a, _>
    }

    /// Resolves only the specified conflicted columns in one atomic operation.
    /// Invalid assignments roll back the operation; other conflicts remain intact.
    /// Caller must authorize resolution and enforce lifecycle/audit policy.
    #[inline(never)]
    pub fn resolve_row<'a>(
        &'a self,
        table: &'a str,
        key: &'a Row,
        values: Vec<(String, Value)>,
    ) -> impl Future<Output = Result<(), QueryError>> + platform::MaybeSend + 'a {
        Box::pin(async move {
            #[cfg(not(any(
                feature = "redb",
                feature = "in-memory",
                all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
            )))]
            let _ = (table, key, &values);
            self.run(async {
                match &self.backend {
                    #[cfg(any(
                        feature = "redb",
                        feature = "in-memory",
                        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                    ))]
                    Backend::Embedded(database) => {
                        database.query_resolve_row(table, key, values).await
                    }
                    #[cfg(feature = "postgres")]
                    Backend::Postgres(_) => Err(unsupported("conflict resolution")),
                    #[cfg(feature = "libsql")]
                    Backend::Libsql(_) => Err(libsql_unsupported("conflict resolution")),
                    #[cfg(feature = "remote")]
                    Backend::Remote(client) => client.resolve_row(table, key, values).await,
                }
            })
            .await
        }) as platform::BoxFuture<'a, _>
    }

    /// Starts a transaction on the embedded or remote backend.
    ///
    /// # Errors
    ///
    /// Returns an error for transport failure or an invalid ready response.
    pub async fn transaction(&self) -> Result<Transaction, QueryError> {
        self.run(async {
            let backend = match &self.backend {
                #[cfg(any(
                    feature = "redb",
                    feature = "in-memory",
                    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                ))]
                Backend::Embedded(database) => {
                    TransactionBackend::Embedded(database.begin_transaction().await?)
                }
                #[cfg(feature = "postgres")]
                Backend::Postgres(client) => {
                    TransactionBackend::Postgres(client.transaction().await?)
                }
                #[cfg(feature = "libsql")]
                Backend::Libsql(client) => TransactionBackend::Libsql(client.transaction().await?),
                #[cfg(feature = "remote")]
                Backend::Remote(client) => {
                    TransactionBackend::Remote(Box::new(Mutex::new(client.transaction().await?)))
                }
            };
            Ok(Transaction {
                backend,
                request_deadline: self.request_deadline,
                migration_incomplete: false,
            })
        })
        .await
    }
    #[cfg(any(
        feature = "redb",
        feature = "in-memory",
        all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) const fn embedded(database: crate::Database) -> Self {
        Self {
            backend: Backend::Embedded(database),
            request_deadline: None,
        }
    }

    /// Sets the budget for each query, transaction creation and transaction operation.
    /// No deadline is configured by default. Clones copy the setting independently;
    /// caller idle time and connection setup are excluded. SQL translation and execution
    /// share one budget. Each transaction operation starts a fresh budget.
    /// Browser Wasm uses browser timers without Tokio; native timed queries require
    /// a Tokio runtime with time enabled. Timeout or cancellation does not prove rollback,
    /// undo a completed write or guarantee interruption of computation. An issued
    /// `IndexedDB` commit remains observed independently of the caller.
    #[must_use]
    pub const fn with_deadline(mut self, deadline: Duration) -> Self {
        self.request_deadline = Some(deadline);
        self
    }

    #[cfg(feature = "remote")]
    /// Connects to a remote SQL service.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid endpoint or connection failure.
    pub async fn connect(endpoint: impl AsRef<str>) -> Result<Self, QueryError> {
        Ok(Self {
            backend: Backend::Remote(SqlClient::tcp(endpoint).await?),
            request_deadline: None,
        })
    }

    #[cfg(feature = "remote")]
    /// Connects to a remote SQL service with a trusted CA.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid TLS or endpoint configuration, or connection failure.
    pub async fn connect_with_ca(
        endpoint: impl AsRef<str>,
        ca_certificate: impl AsRef<[u8]>,
    ) -> Result<Self, QueryError> {
        Ok(Self {
            backend: Backend::Remote(SqlClient::tcp_with_ca(endpoint, ca_certificate).await?),
            request_deadline: None,
        })
    }

    #[cfg(feature = "remote")]
    /// Connects to a remote SQL service with a CA and client identity.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid TLS or endpoint configuration, or connection failure.
    pub async fn connect_with_identity(
        endpoint: impl AsRef<str>,
        ca_certificate: impl AsRef<[u8]>,
        certificate: impl AsRef<[u8]>,
        private_key: impl AsRef<[u8]>,
    ) -> Result<Self, QueryError> {
        Ok(Self {
            backend: Backend::Remote(
                SqlClient::tcp_with_identity(endpoint, ca_certificate, certificate, private_key)
                    .await?,
            ),
            request_deadline: None,
        })
    }

    #[cfg(all(unix, feature = "remote"))]
    /// Connects to a remote SQL service over a Unix socket.
    ///
    /// # Errors
    ///
    /// Returns an error when the socket connection fails.
    pub async fn connect_unix(path: impl Into<PathBuf>) -> Result<Self, QueryError> {
        Ok(Self {
            backend: Backend::Remote(SqlClient::unix(path).await?),
            request_deadline: None,
        })
    }

    async fn run<F, T>(&self, operation: F) -> Result<T, QueryError>
    where
        F: Future<Output = Result<T, QueryError>>,
    {
        match self.request_deadline {
            Some(deadline) => platform::timeout(deadline, operation)
                .await
                .map_err(|_elapsed| {
                    QueryError::new(QueryErrorKind::Timeout, "request deadline exceeded")
                })?,
            None => operation.await,
        }
    }

    async fn run_statement_batch<T>(
        &self,
        operation: impl AsyncFnOnce(&mut bool) -> Result<T, QueryError>,
    ) -> Result<T, QueryError> {
        let mut committing = false;
        let result = self.run(operation(&mut committing)).await;
        result.map_err(|error| {
            if committing && error.kind == QueryErrorKind::Timeout {
                error.with_unknown_commit_outcome()
            } else {
                error
            }
        })
    }

    async fn execute_untimed(
        &self,
        statements: Vec<Statement>,
        committing: &mut bool,
    ) -> Result<Vec<QueryResult>, QueryError> {
        *committing = false;
        if statements.is_empty() {
            return Err(QueryError::new(
                QueryErrorKind::Validation,
                "statement batch must not be empty",
            ));
        }
        match &self.backend {
            #[cfg(any(
                feature = "redb",
                feature = "in-memory",
                all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
            ))]
            Backend::Embedded(database) => database.query_execute_untimed(statements).await,
            #[cfg(feature = "postgres")]
            Backend::Postgres(client) => client.execute(statements, committing).await,
            #[cfg(feature = "libsql")]
            Backend::Libsql(client) => client.execute(statements, committing).await,
            #[cfg(feature = "remote")]
            Backend::Remote(client) => client.execute(statements).await,
        }
    }

    /// Executes statements outside an explicit transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for execution, transport, or a malformed result.
    pub async fn execute(
        &self,
        statements: Vec<Statement>,
    ) -> Result<Vec<QueryResult>, QueryError> {
        self.run_statement_batch(async |committing| {
            self.execute_untimed(statements, committing).await
        })
        .await
    }

    /// Translates and executes one SQL string.
    ///
    /// # Errors
    ///
    /// Returns an error for translation, execution, or transport failure.
    pub async fn translate_and_execute<T: Translator + platform::MaybeSync>(
        &self,
        query: &str,
        translator: &T,
    ) -> Result<Vec<QueryResult>, QueryError> {
        self.run_statement_batch(async |committing| {
            #[cfg(not(any(feature = "remote", feature = "postgres", feature = "libsql")))]
            let _ = committing;
            match &self.backend {
                #[cfg(any(
                    feature = "redb",
                    feature = "in-memory",
                    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                ))]
                Backend::Embedded(database) => {
                    database
                        .query_translate_and_execute(query, translator)
                        .await
                }
                #[cfg(any(feature = "remote", feature = "postgres", feature = "libsql"))]
                #[allow(
                    unreachable_patterns,
                    reason = "backend match arms are feature-dependent"
                )]
                _ => {
                    let statements = translator.translate(query).await.map_err(|error| {
                        QueryError::new(
                            QueryErrorKind::Validation,
                            format!("Translate error: {error}"),
                        )
                    })?;
                    self.execute_untimed(statements, committing).await
                }
            }
        })
        .await
    }

    /// Translates and executes one parameterized SQL string.
    ///
    /// # Errors
    ///
    /// Returns an error for translation, execution, or transport failure.
    pub async fn translate_and_execute_with_params<T: Translator + platform::MaybeSync>(
        &self,
        query: &str,
        params: Option<&QueryParams>,
        translator: &T,
    ) -> Result<Vec<QueryResult>, QueryError> {
        self.run_statement_batch(async |committing| {
            #[cfg(not(any(feature = "remote", feature = "postgres", feature = "libsql")))]
            let _ = committing;
            match &self.backend {
                #[cfg(any(
                    feature = "redb",
                    feature = "in-memory",
                    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                ))]
                Backend::Embedded(database) => {
                    database
                        .query_translate_and_execute_with_params(query, params, translator)
                        .await
                }
                #[cfg(any(feature = "remote", feature = "postgres", feature = "libsql"))]
                #[allow(
                    unreachable_patterns,
                    reason = "backend match arms are feature-dependent"
                )]
                _ => {
                    let statements = translator
                        .translate_with_params(query, params)
                        .await
                        .map_err(|error| {
                            QueryError::new(
                                QueryErrorKind::Validation,
                                format!("Translate error: {error}"),
                            )
                        })?;
                    self.execute_untimed(statements, committing).await
                }
            }
        })
        .await
    }

    /// Translates a query and decodes its single result into typed rows.
    ///
    /// # Errors
    ///
    /// Returns an error for translation, execution, missing results, or row decoding failure.
    ///
    /// # Panics
    ///
    /// Panics if the result list is unexpectedly empty after its length check.
    pub async fn translate_and_select<T: Translator + platform::MaybeSync, U: FromRow>(
        &self,
        query: &str,
        translator: &T,
    ) -> Result<Vec<U>, QueryError> {
        self.run_statement_batch(async |committing| {
            #[cfg(not(any(feature = "remote", feature = "postgres", feature = "libsql")))]
            let _ = committing;
            match &self.backend {
                #[cfg(any(
                    feature = "redb",
                    feature = "in-memory",
                    all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown")
                ))]
                Backend::Embedded(database) => {
                    database.query_translate_and_select(query, translator).await
                }
                #[cfg(any(feature = "remote", feature = "postgres", feature = "libsql"))]
                #[allow(
                    unreachable_patterns,
                    reason = "backend match arms are feature-dependent"
                )]
                _ => {
                    let mut results = self
                        .translate_and_execute_untimed(query, translator, committing)
                        .await?;
                    if results.len() != 1 {
                        return Err(QueryError::new(
                            QueryErrorKind::Rejected,
                            "Invalid query: Expected one query result",
                        ));
                    }
                    results
                        .pop()
                        .expect("result count was checked")
                        .rows_as()
                        .map_err(|error| {
                            QueryError::new(QueryErrorKind::Storage, error.to_string())
                        })
                }
            }
        })
        .await
    }

    #[cfg(any(feature = "remote", feature = "postgres", feature = "libsql"))]
    async fn translate_and_execute_untimed<T: Translator + platform::MaybeSync>(
        &self,
        query: &str,
        translator: &T,
        committing: &mut bool,
    ) -> Result<Vec<QueryResult>, QueryError> {
        let statements = translator.translate(query).await.map_err(|error| {
            QueryError::new(
                QueryErrorKind::Validation,
                format!("Translate error: {error}"),
            )
        })?;
        self.execute_untimed(statements, committing).await
    }

    #[cfg(feature = "sql")]
    /// Executes SQL text outside an explicit transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for translation, execution, or transport failure.
    pub async fn execute_sql(
        &self,
        sql: &str,
        params: Option<&QueryParams>,
    ) -> Result<Vec<QueryResult>, QueryError> {
        self.translate_and_execute_with_params(sql, params, &sql_translator::SqlTranslator)
            .await
    }
}
