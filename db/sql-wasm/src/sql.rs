use std::collections::BTreeMap;
use std::time::Duration;

use ofdb_sql::{Client, Database, QueryParams, QueryResult, Transaction};
use ofdb_value::{encode_value, parse_value};
use serde_json::Value as Json;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::prelude::*;

use crate::error::{facade_error, js_error};

fn parse_json(text: &str) -> Result<serde_json::Value, JsValue> {
    serde_json::from_str(text).map_err(|e| js_error("validation", &e.to_string()))
}

fn write_json(value: &serde_json::Value) -> Result<String, JsValue> {
    serde_json::to_string(value).map_err(|e| js_error("internal", &e.to_string()))
}

#[wasm_bindgen]
pub struct SqlDatabase {
    database: Database,
}

#[cfg(all(feature = "sync", target_arch = "wasm32"))]
impl SqlDatabase {
    pub fn database(&self) -> &Database {
        &self.database
    }

    pub fn from_database(database: Database) -> Self {
        Self { database }
    }
}

/// Subscription lifetime; freeing this handle stops wakeups.
#[wasm_bindgen]
pub struct SqlCommitWatch(futures_util::future::AbortHandle);

impl Drop for SqlCommitWatch {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[wasm_bindgen]
impl SqlDatabase {
    /// Open a SQL database backed by IndexedDB.
    pub async fn open(name: String) -> Result<SqlDatabase, JsValue> {
        let database = Database::open_indexeddb(&name)
            .await
            .map_err(facade_error)?;
        Ok(Self { database })
    }

    /// Create a query handle sharing this database's storage.
    pub fn client(&self) -> SqlClient {
        SqlClient {
            client: self.database.client(),
        }
    }

    /// Read the persisted IndexedDB logical revision without loading rows or history.
    /// With `local_only`, commits that applied another replica's changes are not counted.
    #[cfg(all(feature = "sync", target_arch = "wasm32"))]
    pub async fn commit_revision(&self, local_only: bool) -> Result<u64, JsValue> {
        self.database
            .inspect_logical_commit_revision(local_only, core::convert::identity)
            .await
            .map_err(facade_error)
    }

    /// Observe coalesced physical commits without retaining the SQL database.
    pub fn watch_commits(&self, listener: js_sys::Function) -> Result<SqlCommitWatch, JsValue> {
        let mut subscription = self
            .database
            .subscribe_commits()
            .ok_or_else(|| js_error("unsupported", "SQL commit notifications require IndexedDB"))?;
        let (handle, registration) = futures_util::future::AbortHandle::new_pair();
        wasm_bindgen_futures::spawn_local(async move {
            let task = async move {
                while subscription.changed().await {
                    let _ = listener.call0(&JsValue::UNDEFINED);
                }
            };
            let _ = futures_util::future::Abortable::new(task, registration).await;
        });
        Ok(SqlCommitWatch(handle))
    }

    /// Exchange SQL history v10 over caller-supplied byte frames with bounded memory staging.
    #[cfg(feature = "sync")]
    pub async fn synchronize_history(
        &self,
        transport: &mut crate::sync::JsSqlSyncTransport,
        role: crate::sql_history::SqlHistoryRole,
        can_apply: js_sys::Function,
    ) -> Result<crate::sql_history::SqlHistoryResult, crate::sql_history::JsSqlHistoryError> {
        self.database
            .history_session()
            .exchange(
                transport,
                &ofdb_sql::history::SessionConfig::default(),
                role.into(),
                || core::future::ready(check_history_apply(&can_apply)),
            )
            .await
            .map_err(crate::sql_history::JsSqlHistoryError::from)
            .map(crate::sql_history::SqlHistoryResult::from)
    }
    /// Reconcile two snapshots into a disposable in-memory database without writing either source.
    #[cfg(feature = "sync")]
    pub async fn stage_history(
        &self,
        other: &SqlDatabase,
        policy: String,
    ) -> Result<SqlDatabase, JsValue> {
        let policy = HistoryPolicy::parse(&policy)?;
        let columns = policy.columns();
        let records = policy.records(&columns);
        let staged = self
            .database
            .stage_history(&other.database, &records)
            .await
            .map_err(facade_error)?;
        Ok(Self {
            database: staged.into_memory_database().await.map_err(facade_error)?,
        })
    }

    /// Opens a disposable database for a read-only Pull or candidate validation.
    #[cfg(feature = "sync")]
    pub fn in_memory() -> Self {
        Self {
            database: Database::in_memory(),
        }
    }

    #[cfg(feature = "sync")]
    pub async fn history_revision(&self) -> Result<Vec<u8>, JsValue> {
        Ok(self
            .database
            .history_revision()
            .await
            .map_err(facade_error)?
            .to_vec())
    }

    /// Preflight only. The restore transaction checks the catalog again.
    #[cfg(feature = "sync")]
    pub async fn initial_restore_is_eligible(&self) -> Result<bool, JsValue> {
        self.database
            .initial_restore_is_eligible()
            .await
            .map_err(facade_error)
    }

    /// Reads the local-only tag saved with this restore.
    #[cfg(feature = "sync")]
    pub async fn initial_restore_tag(&self) -> Result<Option<Vec<u8>>, JsValue> {
        self.database
            .initial_restore_tag()
            .await
            .map_err(facade_error)
    }

    /// Replaces the local-only replica tag if the previous bytes match.
    #[cfg(feature = "sync")]
    pub async fn replace_initial_restore_tag(
        &self,
        expected: Option<Vec<u8>>,
        tag: Vec<u8>,
        can_apply: js_sys::Function,
    ) -> Result<bool, JsValue> {
        self.database
            .replace_initial_restore_tag_checked(expected, tag, || check_history_apply(&can_apply))
            .await
            .map_err(facade_error)
    }

    /// Receives SQL history without sending local history, then publishes if still pristine.
    #[cfg(feature = "sync")]
    pub async fn restore_history(
        &self,
        transport: &mut crate::sync::JsSqlSyncTransport,
        signal: js_sys::Object,
        tag: Vec<u8>,
        can_apply: js_sys::Function,
    ) -> Result<(), crate::sql_history::JsSqlHistoryError> {
        self.database
            .history_session()
            .restore(
                transport,
                &ofdb_sql::history::SessionConfig::default(),
                tag,
                || match js_sys::Reflect::get(&signal, &JsValue::from_str("aborted")) {
                    Ok(value) if value.as_bool() == Some(false) => check_history_apply(&can_apply),
                    _ => Err("restore cancelled".into()),
                },
            )
            .await
            .map_err(crate::sql_history::JsSqlHistoryError::from)
    }
}

#[cfg(feature = "sync")]
type PolicyEntry = (String, String, Vec<String>, Vec<String>, Vec<String>);
#[cfg(feature = "sync")]
type PolicyColumns<'a> = (Vec<&'a str>, Vec<&'a str>, Vec<&'a str>);

#[cfg(feature = "sync")]
pub struct HistoryPolicy(Vec<PolicyEntry>);

#[cfg(feature = "sync")]
impl HistoryPolicy {
    pub fn parse(policy: &str) -> Result<Self, JsValue> {
        serde_json::from_str(policy)
            .map(Self)
            .map_err(|_error| js_error("validation", "Invalid history record policy"))
    }

    pub fn columns(&self) -> Vec<PolicyColumns<'_>> {
        self.0
            .iter()
            .map(|(_, _, stable, envelope, resolve_by)| {
                fn names(columns: &[String]) -> Vec<&str> {
                    columns.iter().map(String::as_str).collect()
                }
                (names(stable), names(envelope), names(resolve_by))
            })
            .collect()
    }

    pub fn records<'a>(
        &'a self,
        columns: &'a [PolicyColumns<'a>],
    ) -> Vec<ofdb_sql::HistoryRecord<'a>> {
        self.0
            .iter()
            .zip(columns)
            .map(|((table, identity, ..), (stable, envelope, resolve_by))| {
                ofdb_sql::HistoryRecord {
                    table,
                    identity,
                    stable,
                    envelope,
                    resolve_by,
                }
            })
            .collect()
    }
}

#[cfg(feature = "sync")]
fn check_history_apply(can_apply: &js_sys::Function) -> Result<(), String> {
    if !crate::sync::check_active(can_apply) {
        return Err("local history apply cancelled".into());
    }
    Ok(())
}

#[wasm_bindgen]
pub struct SqlClient {
    client: Client,
}

#[wasm_bindgen]
impl SqlClient {
    /// Apply SQL files, supplied as a JSON object from path to SQL.
    pub async fn migrate(&self, files: String) -> Result<String, JsValue> {
        crate::sql_migration::migrate(&self.client, &files).await
    }

    /// Execute SQL text with optional bound parameters and return results as JSON.
    ///
    /// Parameters are a JSON array for positional placeholders or a JSON object for
    /// named placeholders. Every value uses the owner's lossless tagged codec.
    /// The result is a JSON array of `{ columns, rows }` objects with tagged cells.
    pub async fn execute(&self, sql: String, params: Option<String>) -> Result<String, JsValue> {
        let params = match params {
            Some(params) => Some(parse_params(&params)?),
            None => None,
        };
        let results = self
            .client
            .execute_sql(&sql, params.as_ref())
            .await
            .map_err(facade_error)?;
        write_json(&results_to_json(&results))
    }

    /// Start a transaction that holds statements until commit or rollback.
    pub async fn transaction(&self) -> Result<SqlTransaction, JsValue> {
        let tx = self.client.transaction().await.map_err(facade_error)?;
        Ok(SqlTransaction { tx })
    }

    /// Return a clone of this client with a request deadline in milliseconds.
    pub fn with_deadline(&self, ms: u64) -> SqlClient {
        SqlClient {
            client: self.client.clone().with_deadline(Duration::from_millis(ms)),
        }
    }

    /// Return an independent clone sharing the same storage.
    pub fn clone_client(&self) -> SqlClient {
        SqlClient {
            client: self.client.clone(),
        }
    }
}

#[wasm_bindgen]
pub struct SqlTransaction {
    tx: Transaction,
}

#[wasm_bindgen]
impl SqlTransaction {
    /// Execute SQL text within the transaction.
    pub async fn execute(
        &mut self,
        sql: String,
        params: Option<String>,
    ) -> Result<String, JsValue> {
        let params = match params {
            Some(params) => Some(parse_params(&params)?),
            None => None,
        };
        let results = self
            .tx
            .execute_sql(&sql, params.as_ref())
            .await
            .map_err(facade_error)?;
        write_json(&results_to_json(&results))
    }

    /// Apply SQL files in this transaction without committing it.
    pub async fn migrate(&mut self, files: String) -> Result<String, JsValue> {
        crate::sql_migration::migrate_transaction(&mut self.tx, &files).await
    }

    pub async fn commit(self) -> Result<(), JsValue> {
        self.tx.commit().await.map_err(facade_error)?;
        Ok(())
    }

    pub async fn rollback(self) -> Result<(), JsValue> {
        self.tx.rollback().await.map_err(facade_error)?;
        Ok(())
    }
}

fn results_to_json(results: &[QueryResult]) -> Json {
    Json::Array(
        results
            .iter()
            .map(|result| {
                let columns = result
                    .columns
                    .iter()
                    .map(|column| Json::String(column.name.clone()))
                    .collect::<Vec<_>>();
                let rows = result
                    .rows
                    .iter()
                    .map(|row| Json::Array(row.values.iter().cloned().map(encode_value).collect()))
                    .collect::<Vec<_>>();
                Json::Object(
                    [
                        ("columns".to_owned(), Json::Array(columns)),
                        ("rows".to_owned(), Json::Array(rows)),
                    ]
                    .into_iter()
                    .collect(),
                )
            })
            .collect(),
    )
}

/// Parse bound parameters supplied as JSON by the TypeScript layer.
fn parse_params(text: &str) -> Result<QueryParams, JsValue> {
    match parse_json(text)? {
        Json::Array(values) => Ok(QueryParams::Positional(
            values
                .iter()
                .map(parse_value)
                .collect::<Result<_, _>>()
                .map_err(|error| js_error("validation", &error))?,
        )),
        Json::Object(values) => Ok(QueryParams::Named(
            values
                .iter()
                .map(|(name, value)| Ok((name.clone(), parse_value(value)?)))
                .collect::<Result<BTreeMap<_, _>, String>>()
                .map_err(|error| js_error("validation", &error))?,
        )),
        _ => Err(js_error(
            "validation",
            "query parameters must be a JSON array or object",
        )),
    }
}
