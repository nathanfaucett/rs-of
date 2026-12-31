#![cfg(all(feature = "libsql", feature = "sql"))]

use std::{env, fs};

use ofdb_sql::{Client, ErrorKind, Migration, Value};

#[tokio::test]
async fn local_file_round_trip() {
    let root = tempfile::tempdir().expect("temporary directory");
    let path = root.path().join("local.db");
    let client = Client::open_libsql(&path).await.expect("open libSQL");
    contract(&client, ErrorKind::Rejected).await;
    drop(client);
    let reopened = Client::open_libsql(&path).await.expect("reopen libSQL");
    assert_eq!(
        reopened
            .execute_sql("SELECT label FROM adapter_items", None)
            .await
            .expect("persisted row")[0]
            .rows[0]
            .values,
        vec![Value::Text("committed".into())],
    );
}

#[tokio::test]
#[ignore = "requires a clean sqld namespace at OF_TEST_LIBSQL_URL"]
async fn network_round_trip() {
    let url = env::var("OF_TEST_LIBSQL_URL").expect("sqld URL");
    let client = Client::connect_libsql(&url, "")
        .await
        .expect("connect to sqld");
    contract(&client, ErrorKind::Protocol).await;
    stale_snapshot(&client, ErrorKind::Protocol).await;
    network_commit_response_can_be_lost(&url, &client).await;
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "commit and rollback consume the transaction"
)]
async fn contract(client: &Client, constraint_error: ErrorKind) {
    let migrations = [Migration::new(
        1,
        "items",
        "CREATE TABLE adapter_items (id INTEGER PRIMARY KEY, label TEXT DEFAULT 'initial');
         CREATE UNIQUE INDEX adapter_items_label ON adapter_items (label)",
    )];
    let mut tx = client.transaction().await.expect("open transaction");
    tx.migrate(&migrations)
        .await
        .expect("migrate in transaction");
    tx.rollback().await.expect("discard migration");
    client.migrate(&migrations).await.expect("apply migration");
    client
        .migrate(&migrations)
        .await
        .expect("check migration history");
    let schema = client
        .schema(&["adapter_items"], None)
        .await
        .expect("read schema");
    assert_eq!(
        schema.tables[0].columns[1].default,
        Value::Text("initial".into())
    );
    assert_eq!(schema.indices[0].column_indices, vec![1]);
    assert!(schema.indices[0].unique);
    let unsupported = client
        .execute_sql("CREATE TABLE unsupported_type (id UUID PRIMARY KEY)", None)
        .await
        .expect_err("unsupported type");
    assert_eq!(unsupported.kind, ErrorKind::Unsupported);
    let mut tx = client.transaction().await.expect("open transaction");
    tx.execute_sql("INSERT INTO adapter_items VALUES (1, 'discarded')", None)
        .await
        .expect("write uncommitted data");
    tx.rollback().await.expect("rollback");
    client
        .execute_sql("INSERT INTO adapter_items VALUES (1, 'committed')", None)
        .await
        .expect("commit");
    let mut tx = client.transaction().await.expect("open transaction");
    assert_eq!(
        tx.execute_sql("SELECT label FROM adapter_items", None)
            .await
            .expect("read transaction snapshot")[0]
            .rows[0]
            .values,
        vec![Value::Text("committed".into())]
    );
    let error = tx
        .execute_sql("INSERT INTO adapter_items VALUES (1, 'duplicate')", None)
        .await
        .expect_err("duplicate primary key");
    assert_eq!(error.kind, constraint_error);
    assert_eq!(
        tx.commit()
            .await
            .expect_err("failed transaction cannot commit")
            .kind,
        ErrorKind::Rejected
    );
}

#[tokio::test]
async fn rejects_incompatible_file_without_replacing_it() {
    let root = tempfile::tempdir().expect("temporary directory");
    let path = root.path().join("incompatible.db");
    let bytes = b"incompatible storage file";
    fs::write(&path, bytes).expect("write file");
    let error = Client::open_libsql(&path)
        .await
        .expect_err("reject incompatible file");
    assert_eq!(error.kind, ErrorKind::Protocol);
    assert_eq!(fs::read(path).expect("read original file"), bytes);
}

#[tokio::test]
async fn stale_local_snapshot_cannot_publish() {
    let root = tempfile::tempdir().expect("temporary directory");
    let client = Client::open_libsql(root.path().join("stale.db"))
        .await
        .expect("open");
    stale_snapshot(&client, ErrorKind::Rejected).await;
}

async fn stale_snapshot(client: &Client, stale_error: ErrorKind) {
    client.execute_sql("CREATE TABLE item (id INTEGER PRIMARY KEY, value INTEGER); INSERT INTO item VALUES (1, 10)", None).await.expect("seed");
    let mut stale = client.transaction().await.expect("pin snapshot");
    client
        .execute_sql("UPDATE item SET value = 11 WHERE id = 1", None)
        .await
        .expect("publish concurrent update");
    let read = stale
        .execute_sql("SELECT value FROM item", None)
        .await
        .expect("read pinned value");
    assert_eq!(read[0].rows[0].values, vec![Value::Integer(10)]);
    let error = stale
        .execute_sql("UPDATE item SET value = 12 WHERE id = 1", None)
        .await
        .expect_err("reject stale write");
    assert_eq!(error.kind, stale_error);
    let error = stale.commit().await.expect_err("reject stale commit");
    assert!(!error.commit_outcome_unknown());
    let read = client
        .execute_sql("SELECT value FROM item", None)
        .await
        .expect("read committed value");
    assert_eq!(read[0].rows[0].values, vec![Value::Integer(11)]);
}

async fn network_commit_response_can_be_lost(url: &str, owner: &Client) {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;

    struct Proxy(Child);

    impl Drop for Proxy {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    owner
        .execute_sql("CREATE TABLE fault_items (id INTEGER PRIMARY KEY)", None)
        .await
        .expect("create fault test table");
    let mut proxy = Proxy(
        Command::new("python3")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/libsql_fault_proxy.py"
            ))
            .arg(url)
            .stdout(Stdio::piped())
            .spawn()
            .expect("start fault proxy"),
    );
    let mut port = String::new();
    BufReader::new(proxy.0.stdout.take().expect("proxy stdout"))
        .read_line(&mut port)
        .expect("read fault proxy port");

    for (id, mode, kind) in [
        (1, "drop", ErrorKind::Protocol),
        (2, "delay", ErrorKind::Timeout),
    ] {
        let client =
            Client::connect_libsql(&format!("http://127.0.0.1:{}/{mode}", port.trim()), "")
                .await
                .expect("connect through proxy")
                .with_deadline(Duration::from_millis(750));
        let mut tx = client
            .transaction()
            .await
            .expect("begin proxied transaction");
        tx.execute_sql(&format!("INSERT INTO fault_items VALUES ({id})"), None)
            .await
            .expect("write before commit");
        let error = tx.commit().await.expect_err("commit response interrupted");
        assert_eq!(error.kind, kind);
        assert!(error.commit_outcome_unknown());
        let result = owner
            .execute_sql(&format!("SELECT id FROM fault_items WHERE id = {id}"), None)
            .await
            .expect("read actual committed state");
        assert_eq!(result[0].rows[0].values, vec![Value::Integer(id)]);
    }
}
