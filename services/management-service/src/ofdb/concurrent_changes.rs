use db::concurrent_changes;
use ofdb_sql::Value;

/// Settles one policy column that two Nodes changed at the same time.
///
/// Only setup writes the administrator receipt, so different receipts stay a conflict, which
/// refuses Installation permissions.
#[must_use]
pub fn settle(table: &str, column: &str, values: &[Value]) -> Option<Value> {
    if table == "administrator_provisioning" && values.windows(2).any(|pair| pair[0] != pair[1]) {
        return None;
    }
    concurrent_changes::settle(column, values)
}
