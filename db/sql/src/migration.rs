#[cfg(not(feature = "std"))]
use alloc::{string::String, vec, vec::Vec};
use core::{error::Error as StdError, fmt, mem, time::Duration};

use sha2::{Digest, Sha256};

use crate::{
    Client, Error, ErrorKind, FromRow, FromRowError, QueryParams, Row, Transaction, Translator,
    Value, ValueType, decode, value,
};

const CREATE_HISTORY: &str = "CREATE TABLE _ofdb_migrations (\
    id UUID PRIMARY KEY, \
    version INTEGER, \
    description TEXT, \
    fingerprint BLOB, \
    execution_time INTEGER\
)";

#[cfg(feature = "libsql")]
const CREATE_LIBSQL_HISTORY: &str = "CREATE TABLE _ofdb_migrations (\
    id TEXT PRIMARY KEY, \
    version INTEGER, \
    description TEXT, \
    fingerprint BLOB, \
    execution_time INTEGER\
)";

const HISTORY_COLUMNS: [&str; 4] = ["version", "description", "fingerprint", "execution_time"];

/// One forward SQL batch. Supply the complete, unchanged history in ascending
/// version order. Versions must be unique and strictly increasing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Migration {
    pub version: u32,
    pub description: String,
    pub sql: String,
}

impl Migration {
    pub fn new(version: u32, description: impl Into<String>, sql: impl Into<String>) -> Self {
        Self {
            version,
            description: description.into(),
            sql: sql.into(),
        }
    }
}

/// One applied migration, decoded from a `_ofdb_migrations` history row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationRecord {
    pub version: u32,
    pub description: String,
    pub fingerprint: Vec<u8>,
    pub execution_time: i64,
}

impl FromRow for MigrationRecord {
    fn from_row(row: &Row, columns: &[&str]) -> Result<Self, FromRowError> {
        let version = decode::<i64>(value(row, columns, "version")?, "version")?;
        let version = u32::try_from(version).map_err(|_error| FromRowError::InvalidValue {
            column: String::from("version"),
            expected: ValueType::Integer,
            actual: ValueType::Integer,
        })?;
        Ok(Self {
            version,
            description: decode(value(row, columns, "description")?, "description")?,
            fingerprint: decode(value(row, columns, "fingerprint")?, "fingerprint")?,
            execution_time: decode(value(row, columns, "execution_time")?, "execution_time")?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationResult {
    pub current_version: u32,
    pub applied_versions: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationPhase {
    Plan,
    Begin,
    History,
    Execute,
    Record,
    Commit,
}

/// Migration context with the original structured query error.
/// Display excludes SQL and data. A failed commit has an unknown durable outcome.
#[derive(Clone, PartialEq, Eq)]
pub struct MigrationError {
    pub version: Option<u32>,
    pub phase: MigrationPhase,
    pub source: Error,
}

impl MigrationError {
    const fn new(version: Option<u32>, phase: MigrationPhase, source: Error) -> Self {
        Self {
            version,
            phase,
            source,
        }
    }

    fn invalid(version: Option<u32>, phase: MigrationPhase) -> Self {
        Self::new(
            version,
            phase,
            Error::new(ErrorKind::Validation, "invalid migration plan or history"),
        )
    }

    #[must_use]
    pub fn commit_outcome_unknown(&self) -> bool {
        self.phase == MigrationPhase::Commit && self.source.kind != ErrorKind::Conflict
    }
}

impl fmt::Display for MigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "migration {:?} failed during {:?} ({:?})",
            self.version, self.phase, self.source.kind
        )
    }
}

impl fmt::Debug for MigrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl StdError for MigrationError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&self.source)
    }
}

struct Planned {
    fingerprint: Vec<u8>,
}

impl Client {
    /// Explicitly apply pending migrations, one transaction per version.
    /// No retry is performed. Opening a database never calls this operation.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid plan/history or a failed transaction step.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "commit and rollback consume the transaction"
    )]
    pub async fn migrate(
        &self,
        migrations: &[Migration],
    ) -> Result<MigrationResult, MigrationError> {
        let planned = plan(self.request_deadline, migrations).await?;
        let current_version = migrations.last().map_or(0, |migration| migration.version);
        let mut result = MigrationResult {
            current_version,
            applied_versions: Vec::new(),
        };
        loop {
            let mut tx = self
                .transaction()
                .await
                .map_err(|source| MigrationError::new(None, MigrationPhase::Begin, source))?;
            let decision = read_history(&mut tx, migrations, &planned).await;
            let (exists, applied) = match decision {
                Ok(history) => history,
                Err(error) => {
                    let _ = tx.rollback().await;
                    return Err(error);
                }
            };
            if applied == migrations.len() {
                tx.rollback()
                    .await
                    .map_err(|source| MigrationError::new(None, MigrationPhase::History, source))?;
                return Ok(result);
            }
            let migration = &migrations[applied];
            let pending = apply(&mut tx, migrations, &planned, exists, applied).await;
            if let Err(error) = pending {
                let _ = tx.rollback().await;
                return Err(error);
            }
            tx.commit().await.map_err(|source| {
                MigrationError::new(Some(migration.version), MigrationPhase::Commit, source)
            })?;
            result.applied_versions.push(migration.version);
            if migration.version == current_version {
                return Ok(result);
            }
        }
    }
}

impl Transaction {
    /// Applies pending migrations in this transaction. It never commits.
    /// The caller commits them together with its other statements.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid plan/history or a failed step. A `Plan` error
    /// changes nothing. After any other error, the transaction cannot commit.
    pub async fn migrate(
        &mut self,
        migrations: &[Migration],
    ) -> Result<MigrationResult, MigrationError> {
        let planned = plan(self.request_deadline, migrations).await?;
        let incomplete = mem::replace(&mut self.migration_incomplete, true);
        let (mut exists, applied) = read_history(self, migrations, &planned).await?;
        let mut applied_versions = Vec::with_capacity(migrations.len() - applied);
        for (index, migration) in migrations.iter().enumerate().skip(applied) {
            apply(self, migrations, &planned, exists, index).await?;
            exists = true;
            applied_versions.push(migration.version);
        }
        self.migration_incomplete = incomplete;
        Ok(MigrationResult {
            current_version: migrations.last().map_or(0, |migration| migration.version),
            applied_versions,
        })
    }
}

async fn plan(
    deadline: Option<Duration>,
    migrations: &[Migration],
) -> Result<Vec<Planned>, MigrationError> {
    let mut planned = Vec::with_capacity(migrations.len());
    for (index, migration) in migrations.iter().enumerate() {
        let ordered = index == 0 || migration.version > migrations[index - 1].version;
        let plan = Transaction::run(deadline, async {
            if !ordered
                || migration.description.is_empty()
                || sql_translator::SqlTranslator
                    .translate(&migration.sql)
                    .await
                    .map_err(|error| {
                        Error::new(
                            ErrorKind::Validation,
                            alloc::format!("Translate error: {error}"),
                        )
                    })?
                    .is_empty()
            {
                return Err(Error::new(
                    ErrorKind::Validation,
                    "invalid migration plan or history",
                ));
            }
            Ok(Planned {
                fingerprint: Sha256::digest(migration.sql.as_bytes()).to_vec(),
            })
        })
        .await
        .map_err(|source| {
            MigrationError::new(Some(migration.version), MigrationPhase::Plan, source)
        })?;
        planned.push(plan);
    }
    Ok(planned)
}

async fn read_history(
    tx: &mut Transaction,
    migrations: &[Migration],
    planned: &[Planned],
) -> Result<(bool, usize), MigrationError> {
    let context = |source| MigrationError::new(None, MigrationPhase::History, source);
    if !history_table_exists(tx).await? {
        return Ok((false, 0));
    }
    let history = tx
        .execute_sql(
            "SELECT version, description, fingerprint, execution_time FROM _ofdb_migrations ORDER BY version",
            None,
        )
        .await
        .map_err(context)?;
    let mut rows = history
        .into_iter()
        .next()
        .ok_or_else(|| {
            context(Error::new(
                ErrorKind::Protocol,
                "missing migration history result",
            ))
        })?
        .rows;
    // Databases that ran a migration before they merged each recorded it.
    rows.dedup_by(|right, left| right.values[..3] == left.values[..3]);
    for (index, row) in rows.iter().enumerate() {
        let record = MigrationRecord::from_row(row, &HISTORY_COLUMNS).map_err(|_error| {
            MigrationError::invalid(
                migrations.get(index).map(|m| m.version),
                MigrationPhase::History,
            )
        })?;
        let Some(migration) = migrations.get(index) else {
            return Err(MigrationError::invalid(
                Some(record.version),
                MigrationPhase::History,
            ));
        };
        let Some(plan) = planned.get(index) else {
            return Err(MigrationError::invalid(
                Some(record.version),
                MigrationPhase::History,
            ));
        };
        if record.version != migration.version
            || record.description != migration.description
            || record.fingerprint != plan.fingerprint
        {
            return Err(MigrationError::invalid(
                Some(record.version),
                MigrationPhase::History,
            ));
        }
    }
    Ok((true, rows.len()))
}

async fn history_table_exists(tx: &mut Transaction) -> Result<bool, MigrationError> {
    let context = |source| MigrationError::new(None, MigrationPhase::History, source);
    #[cfg(any(feature = "postgres", feature = "libsql"))]
    if let Some(snapshot) = tx
        .adapter_table_schema("_ofdb_migrations")
        .await
        .map_err(context)?
    {
        let Some(table) = snapshot.tables.first() else {
            return Ok(false);
        };
        let fields: Vec<_> = table
            .columns
            .iter()
            .enumerate()
            .map(|(position, column)| {
                Row::new(vec![
                    Value::from(column.name.as_str()),
                    Value::Type(column.r#type),
                    column.default.clone(),
                    Value::Bool(column.primary_key),
                    Value::Integer(
                        i64::try_from(position)
                            .expect("migration history column position fits i64"),
                    ),
                ])
            })
            .collect();
        let expected = expected_history_fields();
        #[cfg(feature = "libsql")]
        let expected = if tx.is_libsql() {
            let mut expected = expected;
            expected[0].values[1] = Value::Type(ValueType::Text);
            expected
        } else {
            expected
        };
        if fields != expected {
            return Err(MigrationError::invalid(None, MigrationPhase::History));
        }
        return Ok(true);
    }
    let tables = tx
        .execute_sql(
            "SELECT name FROM tables WHERE name = '_ofdb_migrations'",
            None,
        )
        .await
        .map_err(context)?;
    let tables = tables.first().ok_or_else(|| {
        context(Error::new(
            ErrorKind::Protocol,
            "missing migration table result",
        ))
    })?;
    if tables.rows.is_empty() {
        return Ok(false);
    }
    // Equivalent catalog definitions can keep separate Logical Rows after reconciliation.
    let fields = tx.execute_sql("SELECT DISTINCT name, type, default, primary_key, position FROM table_fields WHERE table = '_ofdb_migrations' ORDER BY position", None).await.map_err(context)?;
    let expected = expected_history_fields();
    let fields = fields.first().ok_or_else(|| {
        context(Error::new(
            ErrorKind::Protocol,
            "missing migration fields result",
        ))
    })?;
    if tables.rows.len() != 1 || fields.rows != expected {
        return Err(MigrationError::invalid(None, MigrationPhase::History));
    }
    Ok(true)
}

fn expected_history_fields() -> Vec<Row> {
    vec![
        Row::new(vec![
            Value::from("id"),
            Value::Type(ValueType::Uuid),
            Value::Null,
            Value::Bool(true),
            Value::Integer(0),
        ]),
        Row::new(vec![
            Value::from("version"),
            Value::Type(ValueType::Integer),
            Value::Null,
            Value::Bool(false),
            Value::Integer(1),
        ]),
        Row::new(vec![
            Value::from("description"),
            Value::Type(ValueType::Text),
            Value::Null,
            Value::Bool(false),
            Value::Integer(2),
        ]),
        Row::new(vec![
            Value::from("fingerprint"),
            Value::Type(ValueType::Blob),
            Value::Null,
            Value::Bool(false),
            Value::Integer(3),
        ]),
        Row::new(vec![
            Value::from("execution_time"),
            Value::Type(ValueType::Integer),
            Value::Null,
            Value::Bool(false),
            Value::Integer(4),
        ]),
    ]
}

async fn apply(
    tx: &mut Transaction,
    migrations: &[Migration],
    planned: &[Planned],
    exists: bool,
    applied: usize,
) -> Result<(), MigrationError> {
    let migration = &migrations[applied];
    let context = |phase, source| MigrationError::new(Some(migration.version), phase, source);
    if !exists {
        let create_history = CREATE_HISTORY;
        #[cfg(feature = "libsql")]
        let create_history = if tx.is_libsql() {
            CREATE_LIBSQL_HISTORY
        } else {
            create_history
        };
        tx.execute_sql(create_history, None)
            .await
            .map_err(|source| context(MigrationPhase::History, source))?;
    }
    let start = platform::unix_millis();
    tx.execute_sql(&migration.sql, None)
        .await
        .map_err(|source| context(MigrationPhase::Execute, source))?;
    let execution_time = platform::unix_millis().saturating_sub(start);
    // Migration SQL must not change runner-owned history.
    let history = read_history(tx, &migrations[..applied], &planned[..applied])
        .await
        .map_err(|error| context(MigrationPhase::Record, error.source))?;
    if history != (true, applied) {
        return Err(MigrationError::invalid(
            Some(migration.version),
            MigrationPhase::Record,
        ));
    }
    let params = vec![
        Value::Integer(i64::from(migration.version)),
        Value::from(migration.description.as_str()),
        Value::Blob(planned[applied].fingerprint.clone()),
        Value::Integer(execution_time),
    ];
    #[cfg(feature = "postgres")]
    let id = tx.is_postgres().then(|| Value::Uuid(crate::Uuid::now_v7()));
    #[cfg(not(feature = "postgres"))]
    let id: Option<Value> = None;
    #[cfg(feature = "libsql")]
    let id = if tx.is_libsql() {
        Some(Value::Text(crate::Uuid::now_v7().to_string()))
    } else {
        id
    };
    if let Some(id) = id {
        let mut params = params;
        params.push(id);
        tx.execute_sql(
            "INSERT INTO _ofdb_migrations (version, description, fingerprint, execution_time, id) VALUES ($1, $2, $3, $4, $5)",
            Some(&QueryParams::Positional(params)),
        )
        .await
        .map_err(|source| context(MigrationPhase::Record, source))?;
        return Ok(());
    }
    tx.execute_sql(
        "INSERT INTO _ofdb_migrations (version, description, fingerprint, execution_time) VALUES ($1, $2, $3, $4)",
        Some(&QueryParams::Positional(params)),
    )
    .await
    .map_err(|source| context(MigrationPhase::Record, source))?;
    Ok(())
}
