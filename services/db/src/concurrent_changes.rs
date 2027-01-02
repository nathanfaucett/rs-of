use ofdb_sql::Value;

/// Settles one column that two Nodes changed at the same time.
///
/// The earliest end wins, so a use, a revocation or an expiry never goes back. Every other
/// column keeps the greatest value: the latest update, and a block before an unblock. An owner
/// that needs another rule for a column applies it first.
#[must_use]
pub fn settle(column: &str, values: &[Value]) -> Option<Value> {
    if matches!(column, "created_at" | "consumed_at" | "revoked_at")
        || column.ends_with("expires_at")
    {
        let known = values.iter().filter(|value| **value != Value::Null);
        return known.min().or_else(|| values.first()).cloned();
    }
    values.iter().max().cloned()
}

#[cfg(test)]
mod tests {
    use ofdb_sql::Value::{Integer, Null};

    use super::settle;

    #[test]
    fn an_end_never_goes_back_and_an_update_never_gets_older() {
        for column in ["consumed_at", "revoked_at", "client_secret_expires_at"] {
            for values in [
                [Null, Integer(7)],
                [Integer(7), Null],
                [Integer(9), Integer(7)],
            ] {
                assert_eq!(settle(column, &values), Some(Integer(7)), "{column}");
            }
            assert_eq!(settle(column, &[Null, Null]), Some(Null));
        }
        for column in ["updated_at", "blocked", "blocked_at"] {
            assert_eq!(settle(column, &[Integer(1), Integer(0)]), Some(Integer(1)));
        }
    }
}
