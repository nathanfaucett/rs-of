#![cfg(all(feature = "sql", feature = "in-memory"))]
#![allow(
    clippy::significant_drop_tightening,
    reason = "commit and rollback consume the transaction"
)]

#[cfg(all(feature = "remote", feature = "server"))]
use std::{net::TcpListener, time::Duration};

use futures::executor::block_on;
#[cfg(all(feature = "remote", feature = "server"))]
use tokio::{
    sync::oneshot,
    time::{sleep, timeout},
};

use ofdb_sql::{Client, Database, ErrorKind, Migration, MigrationPhase, Row};

const CREATE: &str =
    "CREATE TABLE items (id INTEGER PRIMARY KEY, amount INTEGER); INSERT INTO items VALUES (1, 10)";

fn plan() -> [Migration; 2] {
    [
        Migration::new(1, "create", CREATE),
        Migration::new(3, "raise", "UPDATE items SET amount = 20"),
    ]
}

async fn rows(client: &Client, sql: &str) -> Vec<Row> {
    client.execute_sql(sql, None).await.expect("read rows")[0]
        .rows
        .clone()
}

async fn table_count(client: &Client) -> usize {
    rows(
        client,
        "SELECT name FROM tables WHERE name = 'items' OR name = '_ofdb_migrations'",
    )
    .await
    .len()
}

async fn runs_without_committing(client: &Client) {
    let mut rolled_back = client.transaction().await.expect("begin");
    let result = rolled_back.migrate(&plan()).await.expect("migrate");
    assert_eq!(result.applied_versions, [1, 3]);
    assert_eq!(result.current_version, 3);
    rolled_back.rollback().await.expect("roll back");
    assert_eq!(table_count(client).await, 0);

    client.migrate(&plan()[..1]).await.expect("first version");
    let mut transaction = client.transaction().await.expect("begin");
    let pending = transaction.migrate(&plan()).await.expect("pending only");
    assert_eq!(pending.applied_versions, [3]);
    let repeated = transaction.migrate(&plan()).await.expect("current");
    assert_eq!(repeated.applied_versions, [] as [u32; 0]);
    assert_eq!(repeated.current_version, 3);
    transaction
        .execute_sql("INSERT INTO items VALUES (2, 30)", None)
        .await
        .expect("application write");
    transaction.commit().await.expect("commit");
    assert_eq!(
        rows(client, "SELECT id, amount FROM items ORDER BY id").await,
        [Row::from([1_i64, 20]), Row::from([2_i64, 30])]
    );
    assert_eq!(
        client
            .migrate(&plan())
            .await
            .expect("client reads the same history")
            .applied_versions,
        [] as [u32; 0]
    );
}

async fn failure_prevents_commit(client: &Client) {
    for (plan, phase, version) in [
        (
            vec![
                Migration::new(1, "create", CREATE),
                Migration::new(2, "fail", "INSERT INTO missing VALUES (1)"),
            ],
            MigrationPhase::Execute,
            Some(2),
        ),
        // These statements succeed, so only the runner knows that the work is not complete.
        (
            vec![
                Migration::new(1, "create", CREATE),
                Migration::new(2, "tamper", "DELETE FROM _ofdb_migrations"),
            ],
            MigrationPhase::Record,
            Some(2),
        ),
    ] {
        let mut transaction = client.transaction().await.expect("begin");
        let error = transaction.migrate(&plan).await.expect_err("fail part way");
        assert_eq!(error.phase, phase);
        assert_eq!(error.version, version);
        let error = transaction.commit().await.expect_err("commit is refused");
        assert_eq!(error.kind, ErrorKind::Rejected);
        assert_eq!(table_count(client).await, 0);
    }
}

async fn suite(client: &Client) {
    failure_prevents_commit(client).await;
    runs_without_committing(client).await;
}

#[test]
fn embedded_transaction_runs_pending_migrations_and_never_commits() {
    block_on(suite(&Database::in_memory().client()));
}

#[test]
fn incompatible_history_prevents_commit() {
    block_on(async {
        let client = Database::in_memory().client();
        client.migrate(&plan()).await.expect("migrate");
        let mut transaction = client.transaction().await.expect("begin");
        transaction
            .execute_sql("UPDATE items SET amount = 99", None)
            .await
            .expect("application write");
        let error = transaction.migrate(&[]).await.expect_err("newer history");
        assert_eq!(error.phase, MigrationPhase::History);
        transaction.commit().await.expect_err("commit is refused");
        assert_eq!(
            rows(&client, "SELECT amount FROM items").await,
            [Row::from([20_i64])]
        );
    });
}

#[test]
fn an_invalid_plan_changes_nothing_in_the_transaction() {
    block_on(async {
        let client = Database::in_memory().client();
        let mut transaction = client.transaction().await.expect("begin");
        let error = transaction
            .migrate(&[
                Migration::new(1, "create", CREATE),
                Migration::new(1, "again", CREATE),
            ])
            .await
            .expect_err("duplicate version");
        assert_eq!(error.phase, MigrationPhase::Plan);
        let applied = transaction.migrate(&plan()).await.expect("corrected plan");
        assert_eq!(applied.applied_versions, [1, 3]);
        transaction.commit().await.expect("commit");
        assert_eq!(table_count(&client).await, 2);
    });
}

#[cfg(all(feature = "remote", feature = "server"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn remote_transaction_runs_pending_migrations_and_never_commits() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("reserve port");
    let address = listener.local_addr().expect("local address");
    drop(listener);
    let database = Database::in_memory();
    let (shutdown, signal) = oneshot::channel();
    let server = tokio::spawn(async move {
        database
            .serve_tcp(address, async {
                let _ = signal.await;
            })
            .await
            .expect("serve database");
    });
    let client = timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(client) = Client::connect(format!("http://{address}")).await {
                break client;
            }
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("server starts");
    suite(&client).await;
    drop(client);
    shutdown.send(()).expect("stop server");
    server.await.expect("join server");
}
