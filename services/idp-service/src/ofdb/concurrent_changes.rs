use db::concurrent_changes;
use ofdb_sql::{Uuid, Value};
use serde_json::Value as Json;

/// Settles one Identity column that two Nodes changed at the same time.
///
/// The result never gives more access than each of the two changes gave. Two different secrets
/// settle to none, so the owner must set a new one.
#[must_use]
pub fn settle(table: &str, column: &str, values: &[Value]) -> Option<Value> {
    if values.windows(2).all(|pair| pair[0] == pair[1]) {
        return values.first().cloned();
    }
    match (table, column) {
        ("local_user_password_verifiers", "password_hash")
        | ("local_client_secret_verifiers", "secret_hash") => Some(Value::Text(String::new())),
        ("local_client_secret_verifiers", "secret_revision") => Some(Value::Uuid(Uuid::nil())),
        ("clients", "secret_revision") => Some(Value::Null),
        // A withdrawn issuer key does not sign again, and a Client keeps its authentication.
        ("issuer_keys", "active_issuer")
        | ("clients", "client_type" | "token_endpoint_auth_method")
        | (_, "verified") => values.iter().min().cloned(),
        (
            "clients",
            "redirect_uris"
            | "allowed_grant_types"
            | "response_types"
            | "allowed_scopes"
            | "allowed_audiences",
        ) => Some(common_entries(values)),
        _ => concurrent_changes::settle(column, values),
    }
}

/// Keeps the entries that every list has. An unreadable list has none.
fn common_entries(values: &[Value]) -> Value {
    let mut lists = values
        .iter()
        .map(|value| match value {
            Value::Text(list) => serde_json::from_str::<Vec<Json>>(list).unwrap_or_default(),
            _ => Vec::new(),
        })
        .collect::<Vec<_>>();
    lists.sort_by_cached_key(|list| Json::from(list.clone()).to_string());
    let mut common = lists.pop().unwrap_or_default();
    common.retain(|entry| lists.iter().all(|list| list.contains(entry)));
    Value::Text(Json::from(common).to_string())
}
