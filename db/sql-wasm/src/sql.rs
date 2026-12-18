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

    /// Exchange SQL history v7 over caller-supplied byte frames with bounded memory staging.
    #[cfg(feature = "sync")]
    pub async fn synchronize_history(
        &self,
        transport: &mut crate::sync::JsSqlSyncTransport,
        role: crate::sql_history::SqlHistoryRole,
        can_apply: js_sys::Function,
    ) -> Result<crate::sql_history::SqlHistoryResult, crate::sql_history::JsSqlHistoryError> {
        self.database
            .history_session().exchange(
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
        type Policy = Vec<(String, String, Vec<String>, Vec<String>, Vec<String>)>;
        let policy: Policy = serde_json::from_str(&policy)
            .map_err(|_error| js_error("validation", "Invalid history record policy"))?;
        let columns = policy
            .iter()
            .map(|(_, _, stable, envelope, resolve_by)| {
                (
                    stable.iter().map(String::as_str).collect::<Vec<_>>(),
                    envelope.iter().map(String::as_str).collect::<Vec<_>>(),
                    resolve_by.iter().map(String::as_str).collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>();
        let records = policy
            .iter()
            .zip(&columns)
            .map(|((table, identity, ..), (stable, envelope, resolve_by))| {
                ofdb_sql::HistoryRecord {
                    table,
                    identity,
                    stable,
                    envelope,
                    resolve_by,
                }
            })
            .collect::<Vec<_>>();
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

    /// Inspects the decimal IndexedDB commit revision in a synchronous callback.
    #[cfg(feature = "sync")]
    pub async fn inspect_commit_revision(
        &self,
        inspect: js_sys::Function,
    ) -> Result<JsValue, JsValue> {
        self.database
            .inspect_commit_revision(move |revision| {
                inspect.call1(
                    &JsValue::UNDEFINED,
                    &JsValue::from_str(&revision.to_string()),
                )
            })
            .await
            .map_err(facade_error)?
    }

    /// Changes local history and saves the first replica tag together, after remote receipt confirmation.
    #[cfg(feature = "sync")]
    pub async fn publish_local_history(
        &self,
        staged: &Self,
        expected: Vec<u8>,
        candidate: Vec<u8>,
        tag: Option<Vec<u8>>,
        can_apply: js_sys::Function,
    ) -> Result<(), JsValue> {
        let invalid_revision = |_| js_error("validation", "Expected a 32-byte history revision");
        self.database
            .publish_local_history(
                &staged.database,
                expected.try_into().map_err(invalid_revision)?,
                candidate.try_into().map_err(invalid_revision)?,
                tag,
                || check_history_apply(&can_apply),
            )
            .await
            .map_err(crate::sql_history::history_error)
    }

    /// Preflight only. The restore transaction checks the catalog again.
    #[cfg(feature = "sync")]
    pub async fn initial_restore_is_eligible(&self) -> Result<bool, JsValue> {
        Ok(self
            .database
            .initial_restore_is_eligible()
            .await
            .map_err(facade_error)?)
    }

    /// Reads the local-only tag saved with this restore.
    #[cfg(feature = "sync")]
    pub async fn initial_restore_tag(&self) -> Result<Option<Vec<u8>>, JsValue> {
        Ok(self
            .database
            .initial_restore_tag()
            .await
            .map_err(facade_error)?)
    }

    /// Replaces the local-only replica tag if the previous bytes match.
    #[cfg(feature = "sync")]
    pub async fn replace_initial_restore_tag(
        &self,
        expected: Option<Vec<u8>>,
        tag: Vec<u8>,
        can_apply: js_sys::Function,
    ) -> Result<bool, JsValue> {
        Ok(self
            .database
            .replace_initial_restore_tag_checked(expected, tag, || check_history_apply(&can_apply))
            .await
            .map_err(facade_error)?)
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
            .restore_resource_history_memory(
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
    /// Apply the complete application migration history through the Rust runner.
    pub async fn migrate(&self, migrations: String) -> Result<String, JsValue> {
        crate::sql_migration::migrate(&self.client, &migrations).await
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
