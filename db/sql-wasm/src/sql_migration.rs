use std::collections::BTreeMap;

use ofdb_sql::{
    Client, Error, ErrorKind, Migration, MigrationError, MigrationPhase, MigrationResult,
    Transaction,
};
use serde_json::json;
use wasm_bindgen::JsValue;

pub(crate) async fn migrate(client: &Client, files: &str) -> Result<String, JsValue> {
    let migrations = parse_files(files).map_err(to_js)?;
    let result = client.migrate(&migrations).await.map_err(to_js)?;
    Ok(result_json(&result))
}

pub(crate) async fn migrate_transaction(
    transaction: &mut Transaction,
    files: &str,
) -> Result<String, JsValue> {
    let migrations = parse_files(files).map_err(to_js)?;
    let result = transaction.migrate(&migrations).await.map_err(to_js)?;
    Ok(result_json(&result))
}

fn parse_files(text: &str) -> Result<Vec<Migration>, MigrationError> {
    let files: BTreeMap<String, String> =
        serde_json::from_str(text).map_err(|_| MigrationError {
            version: None,
            phase: MigrationPhase::Plan,
            source: Error::new(ErrorKind::Validation, "invalid migration input"),
        })?;
    Migration::from_files(
        files
            .iter()
            .map(|(path, sql)| (path.as_str(), sql.as_str())),
    )
}

fn result_json(result: &MigrationResult) -> String {
    json!({
        "currentVersion": result.current_version,
        "appliedVersions": result.applied_versions,
    })
    .to_string()
}

fn to_js(error: MigrationError) -> JsValue {
    let value = crate::error::js_error(
        crate::error::query_kind(error.source.kind),
        &error.to_string(),
    );
    let details = json!({
        "version": error.version,
        "phase": format!("{:?}", error.phase),
        "outcome": if error.commit_outcome_unknown() { Some("unknown") } else { None },
    });
    let _ = js_sys::Reflect::set(
        &value,
        &JsValue::from_str("migration"),
        &JsValue::from_str(&details.to_string()),
    );
    value
}
