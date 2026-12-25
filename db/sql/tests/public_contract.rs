#![cfg(all(feature = "sql", any(feature = "in-memory", feature = "redb")))]

use std::{future::pending, slice::from_ref, time::Duration};

use ofdb_sql::{
    Client, Database, ErrorKind, Migration, MigrationPhase, QueryParams, Statement, TranslateError,
    Translator, Value,
};

struct PendingTranslator;

impl Translator for PendingTranslator {
    fn translate_with_params(
        &self,
        _sql: &str,
        _params: Option<&QueryParams>,
    ) -> impl Future<Output = Result<Vec<Statement>, TranslateError>> {
        pending()
    }
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "commit and rollback consume their transactions"
)]
async fn check_contract(client: &Client) {
    let initial = Migration::new(
        1,
        "items",
        "CREATE TABLE items (id INTEGER PRIMARY KEY); INSERT INTO items VALUES (1)",
    );
    client
        .migrate(from_ref(&initial))
        .await
        .expect("apply initial migration");

    let mut transaction = client.transaction().await.expect("begin");
    transaction
        .execute_sql("INSERT INTO items VALUES (2)", None)
        .await
        .expect("stage insert");
    let own_rows = transaction
        .execute_sql("SELECT id FROM items ORDER BY id", None)
        .await
        .expect("read staged rows");
    assert_eq!(own_rows[0].rows.len(), 2);
    transaction.rollback().await.expect("rollback");

    let changed = Migration::new(1, "items", "DROP TABLE items");
    let rejected = client
        .migrate(&[changed])
        .await
        .expect_err("reject altered migration");
    assert_eq!(rejected.phase, MigrationPhase::History);
    assert_eq!(rejected.source.kind, ErrorKind::Validation);

    let timed = client.clone().with_deadline(Duration::from_millis(100));
    let mut snapshot = timed.transaction().await.expect("begin timed snapshot");
    let error = snapshot
        .translate_and_execute("pending", &PendingTranslator)
        .await
        .expect_err("translation deadline");
    assert_eq!(error.kind, ErrorKind::Timeout);
    assert!(!error.commit_outcome_unknown());
    snapshot.rollback().await.expect("release timed snapshot");

    let mut transaction = client.transaction().await.expect("begin committed write");
    transaction
        .execute_sql("INSERT INTO items VALUES (3)", None)
        .await
        .expect("stage durable row");
    transaction.commit().await.expect("commit durable row");

    let durable = client
        .execute_sql("SELECT id FROM items ORDER BY id", None)
        .await
        .expect("read durable rows");
    assert_eq!(durable[0].rows.len(), 2);
    assert_eq!(durable[0].rows[0].values, [Value::Integer(1)]);
    assert_eq!(durable[0].rows[1].values, [Value::Integer(3)]);
}

#[cfg(feature = "in-memory")]
#[tokio::test]
async fn memory_contract() {
    check_contract(&Database::in_memory().client()).await;
}

#[cfg(feature = "redb")]
#[tokio::test]
async fn redb_contract() {
    let root = tempfile::tempdir().expect("database directory");
    let database = Database::open(root.path().join("items.redb")).expect("open database");
    check_contract(&database.client()).await;
}
