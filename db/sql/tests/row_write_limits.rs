#![cfg(all(feature = "sql", feature = "in-memory"))]

use ofdb_sql::{
    Database, ErrorKind, MAX_ROW_HISTORY_BYTES, MAX_ROW_PAYLOAD_BYTES, RowWriteLimits, Value,
};

#[tokio::test]
async fn database_exposes_and_enforces_row_write_limits() {
    let database = Database::in_memory();
    assert_eq!(
        database.row_write_limits().expect("default limits"),
        RowWriteLimits {
            max_row_payload_bytes: MAX_ROW_PAYLOAD_BYTES,
            max_row_history_bytes: MAX_ROW_HISTORY_BYTES,
        }
    );
    database
        .set_row_write_limits(RowWriteLimits {
            max_row_payload_bytes: 256,
            max_row_history_bytes: 512,
        })
        .expect("set limits");
    let client = database.client();
    client
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY, body TEXT NOT NULL)",
            None,
        )
        .await
        .expect("create items");
    let error = client
        .execute_sql(
            &format!("INSERT INTO items (body) VALUES ('{}')", "x".repeat(400)),
            None,
        )
        .await
        .expect_err("oversized insert rejected");
    assert_eq!(error.kind, ErrorKind::LimitExceeded);
    let rows = client
        .execute_sql("SELECT id, body FROM items", None)
        .await
        .expect("select items");
    assert_eq!(rows[0].rows, []);
    client
        .execute_sql("INSERT INTO items (body) VALUES ('ok')", None)
        .await
        .expect("small insert succeeds");
    let rows = client
        .execute_sql("SELECT body FROM items", None)
        .await
        .expect("select ok item");
    assert_eq!(rows[0].rows[0].values[0], Value::Text("ok".into()));
}

#[tokio::test]
async fn table_names_that_sync_peers_reject_fail_at_create() {
    let database = Database::in_memory();
    let error = database
        .client()
        .execute_sql(
            &format!("CREATE TABLE \"{}\" (id UUID PRIMARY KEY)", "t".repeat(256)),
            None,
        )
        .await
        .expect_err("long table name rejected");
    assert_eq!(error.kind, ErrorKind::LimitExceeded);
}
