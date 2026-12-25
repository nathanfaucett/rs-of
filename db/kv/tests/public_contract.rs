#![cfg(feature = "in-memory")]

use ofdb_kv::{Database, Error, ErrorKind, Value};

#[tokio::test]
async fn memory_contract() {
    exercise(&Database::in_memory()).await;
}

#[cfg(feature = "redb")]
#[tokio::test]
async fn file_contract() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("contract.redb");
    {
        let database = Database::open(&path).expect("open database");
        exercise(&database).await;
    }
    let database = Database::open_existing(&path).expect("reopen database");
    assert_eq!(
        database.client().scan_all().await.expect("retained state"),
        visible()
    );
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "test transactions are consumed by commit or rollback"
)]
async fn exercise(database: &Database) {
    let client = database.client();
    let mut transaction = client.transaction().await.expect("begin writes");
    transaction
        .set("item:a", 42_i64, None)
        .await
        .expect("set integer");
    transaction
        .set("item:b", Value::Null, None)
        .await
        .expect("set null");
    transaction
        .set("item:c", true, None)
        .await
        .expect("set value to delete");
    transaction
        .set("item:expired", true, Some(0))
        .await
        .expect("set past expiry");
    assert_eq!(
        transaction.get("item:a").await.expect("read staged value"),
        Some(Value::Integer(42))
    );
    transaction.commit().await.expect("commit writes");
    #[cfg(feature = "sync")]
    let older = database
        .export_snapshots()
        .await
        .expect("export old generations");

    let mut transaction = client.transaction().await.expect("begin discarded writes");
    transaction.delete("item:a").await.expect("stage delete");
    transaction
        .set("item:discarded", true, None)
        .await
        .expect("stage insert");
    transaction.rollback().await.expect("rollback writes");

    client
        .delete("item:b")
        .await
        .expect("delete old generation");
    client.delete("item:c").await.expect("delete another key");
    #[cfg(feature = "sync")]
    database
        .import_snapshots(older.clone())
        .await
        .expect("merge pre-delete snapshots");
    assert_eq!(client.get("item:b").await.expect("read deleted key"), None);
    assert_eq!(
        client.get("item:expired").await.expect("read expired key"),
        None
    );
    client
        .set("item:b", Value::Blob(vec![0, 255]), None)
        .await
        .expect("recreate key");
    #[cfg(feature = "sync")]
    database
        .import_snapshots(older)
        .await
        .expect("merge older generations again");
    assert_eq!(
        client.scan_all().await.expect("scan visible keys"),
        visible()
    );
    assert_eq!(
        client.scan_prefix("item:").await.expect("prefix scan"),
        visible()
    );
    assert_eq!(
        client
            .scan("item:a", "item:b")
            .await
            .expect("half-open range"),
        vec![("item:a".into(), Value::Integer(42))]
    );
}

#[cfg(feature = "redb")]
#[tokio::test(start_paused = true)]
#[allow(
    clippy::significant_drop_tightening,
    reason = "test transactions are consumed by rollback"
)]
async fn file_writer_deadline_expires_while_another_transaction_holds_admission() {
    use std::time::Duration;

    let directory = tempfile::tempdir().expect("temporary directory");
    let database = Database::open(directory.path().join("deadline.redb")).expect("open database");
    let client = database.client();
    let mut writer = client.transaction().await.expect("hold writer admission");
    writer
        .set("staged", true, None)
        .await
        .expect("stage a value");
    let timed = client.clone().with_deadline(Duration::from_millis(10));
    assert_eq!(
        timed.set("timed-out", true, None).await,
        Err(Error::Timeout)
    );
    writer.rollback().await.expect("release admission");
    assert!(
        client
            .scan_all()
            .await
            .expect("read committed state")
            .is_empty()
    );
    timed
        .set("new", true, None)
        .await
        .expect("next write can proceed");
}

fn visible() -> Vec<(String, Value)> {
    vec![
        ("item:a".into(), Value::Integer(42)),
        ("item:b".into(), Value::Blob(vec![0, 255])),
    ]
}

#[tokio::test]
async fn stale_memory_commit_publishes_no_writes() {
    exercise_stale_commit(&Database::in_memory()).await;
}

#[cfg(feature = "redb")]
#[tokio::test]
async fn stale_shared_file_commit_publishes_no_writes() {
    use ofdb_kv::SharedHost;

    let directory = tempfile::tempdir().expect("temporary directory");
    let host = SharedHost::create(directory.path().join("shared.redb")).expect("open shared host");
    let database = Database::open_shared(&host, "contract").expect("open namespace");
    exercise_stale_commit(&database).await;
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "the test consumes the stale transaction at commit"
)]
async fn exercise_stale_commit(database: &Database) {
    let client = database.client();
    client.set("key", 1_i64, None).await.expect("seed value");
    let mut stale = client.transaction().await.expect("begin transaction");
    stale
        .set("key", 2_i64, None)
        .await
        .expect("stage overwrite");
    stale
        .set("partial", true, None)
        .await
        .expect("stage another key");
    client
        .set("key", 3_i64, None)
        .await
        .expect("commit newer value");

    assert!(matches!(
        stale.commit().await,
        Err(Error::Storage {
            kind: ErrorKind::Conflict,
            ..
        })
    ));
    assert_eq!(
        client.scan_all().await.expect("read after conflict"),
        vec![("key".into(), Value::Integer(3))]
    );
}
