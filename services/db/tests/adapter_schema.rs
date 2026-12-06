#![cfg(all(feature = "native", feature = "ofdb"))]

use std::sync::Arc;

use db::{
    adapters::{EmbeddedDatabase, MemoryDatabase},
    ofdb::initialize,
};
use ofdb_sql::Database as SqlDatabase;
use tempfile::tempdir;

const TEST_SCHEMA: &str = "CREATE TABLE records (id UUID PRIMARY KEY, handle TEXT);";

#[tokio::test]
async fn memory_adapter_does_not_initialize_owner_schemas() {
    let adapter = MemoryDatabase::new().await.expect("memory adapter");
    let client = adapter.client();
    client
        .execute_sql("SELECT * FROM users LIMIT 0", None)
        .await
        .expect_err("Identity owns its schema");
    client
        .transaction()
        .await
        .expect("transaction")
        .rollback()
        .await
        .expect("rollback");
}

#[tokio::test]
async fn embedded_adapter_does_not_initialize_owner_schemas() {
    let dir = tempdir().expect("temp dir");
    let adapter = EmbeddedDatabase::open_file(dir.path().join("unified.redb"))
        .await
        .expect("embedded adapter");
    let client = adapter.client();
    for table in ["users", "devices", "databases"] {
        client
            .execute_sql(&format!("SELECT * FROM {table} LIMIT 0"), None)
            .await
            .expect_err("owner schema must be initialized by its service");
    }
}

#[tokio::test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "the test commits and rolls back both transactions explicitly"
)]
async fn explicitly_initialized_schema_persists_and_reopens() {
    let dir = tempdir().expect("temp dir");
    let path = dir.path().join("unified.redb");

    {
        let adapter = EmbeddedDatabase::open_file(&path).await.expect("open");
        let client = adapter.client();
        initialize(&client, TEST_SCHEMA).await.expect("initialize");
        initialize(&client, TEST_SCHEMA).await.expect("idempotent");
        let mut txn = client.transaction().await.expect("txn");
        txn.execute_sql("INSERT INTO records (handle) VALUES ('shared')", None)
            .await
            .expect("write record");
        txn.commit().await.expect("commit");
    };

    {
        let adapter = EmbeddedDatabase::open_file(&path).await.expect("reopen");
        let client = adapter.client();
        initialize(&client, TEST_SCHEMA)
            .await
            .expect("reopen schema");
        let result = client
            .execute_sql("SELECT handle FROM records", None)
            .await
            .expect("read committed");
        assert_eq!(result[0].rows.len(), 1);

        let mut txn = client.transaction().await.expect("txn");
        txn.execute_sql("DELETE FROM records", None)
            .await
            .expect("delete inside txn");
        txn.rollback().await.expect("rollback");
        let result = client
            .execute_sql("SELECT handle FROM records", None)
            .await
            .expect("read rolled back");
        assert_eq!(result[0].rows.len(), 1);
    }
}

#[tokio::test]
async fn shared_injected_database_keeps_owner_initialization_explicit() {
    let dir = tempdir().expect("temp dir");
    let shared = Arc::new(
        EmbeddedDatabase::open_file(dir.path().join("unified.redb"))
            .await
            .expect("shared database"),
    );
    let shared_database = shared.database.clone();

    let adapter = db::local_database(dir.path(), Some(Arc::new(shared_database)))
        .await
        .expect("local with injected database");
    adapter
        .client()
        .execute_sql("SELECT * FROM users LIMIT 0", None)
        .await
        .expect_err("injected database does not imply Identity schema");
}

#[tokio::test]
async fn in_memory_sql_facade_accepts_explicit_schema_initialization() {
    let database = SqlDatabase::in_memory();
    let client = database.client();
    initialize(&client, TEST_SCHEMA)
        .await
        .expect("explicit schema initialization");
    client
        .execute_sql("SELECT * FROM records LIMIT 0", None)
        .await
        .expect("initialized table");
}
