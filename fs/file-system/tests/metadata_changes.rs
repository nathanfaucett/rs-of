mod common;

use std::{env, fs, path::PathBuf, time::Duration};

use tokio::sync::broadcast::error::RecvError;
use tokio::time::timeout;
use uuid::Uuid;

use common::exchange_metadata;
use file_system::{FileSystem, Residency};

fn root() -> PathBuf {
    env::temp_dir().join(format!("file-system-changes-{}", Uuid::now_v7()))
}

async fn open_filesystem() -> (FileSystem<u8>, PathBuf) {
    let root = root();
    let file_system = FileSystem::open(&root, 7_u8)
        .await
        .expect("open filesystem");
    file_system
        .set_residency("", Residency::Full)
        .await
        .expect("set residency");
    (file_system, root)
}

#[tokio::test]
async fn local_writes_wake_a_metadata_subscriber() {
    let (file_system, root) = open_filesystem().await;
    let mut changes = file_system
        .subscribe_metadata_changes()
        .expect("embedded root");

    file_system
        .client()
        .write("notes.txt", b"content")
        .await
        .expect("write");
    file_system
        .client()
        .create_dir("notes")
        .await
        .expect("create directory");
    file_system
        .client()
        .delete("notes.txt")
        .await
        .expect("delete file");
    file_system
        .client()
        .rename("notes", "archive")
        .await
        .expect("rename directory");

    for _ in 0..4 {
        timeout(Duration::from_secs(5), changes.recv())
            .await
            .expect("metadata change wakeup")
            .expect("change channel stays open");
    }

    fs::remove_dir_all(root).expect("remove test root");
}

#[tokio::test]
async fn a_caught_up_subscriber_has_no_backlog_to_replay() {
    let (file_system, root) = open_filesystem().await;
    let mut changes = file_system
        .subscribe_metadata_changes()
        .expect("embedded root");

    for index in 0..5_u8 {
        file_system
            .client()
            .write(&format!("note-{index}.txt"), b"content")
            .await
            .expect("write");
    }

    let mut wakeups = 0;
    for _ in 0..8 {
        match timeout(Duration::from_millis(100), changes.recv()).await {
            Ok(Ok(())) => wakeups += 1,
            // A lagged subscriber reconciles again, so keep draining the backlog.
            Ok(Err(_)) => {}
            Err(_) => break,
        }
    }
    assert!((1..=5).contains(&wakeups), "each write wakes at most once");
    assert!(
        timeout(Duration::from_millis(100), changes.recv())
            .await
            .is_err(),
        "a caught-up subscriber has nothing to replay"
    );

    fs::remove_dir_all(root).expect("remove test root");
}

#[tokio::test]
async fn a_lagged_subscriber_is_woken_to_reconcile_again() {
    let (file_system, root) = open_filesystem().await;
    let mut changes = file_system
        .subscribe_metadata_changes()
        .expect("embedded root");

    for index in 0..32_u8 {
        file_system
            .client()
            .write(&format!("burst-{index}.txt"), b"content")
            .await
            .expect("write");
    }

    let woken = timeout(Duration::from_secs(5), changes.recv())
        .await
        .expect("lagged subscriber still wakes");
    assert!(matches!(woken, Err(RecvError::Lagged(missed)) if missed > 0));
    changes.recv().await.expect("retained wakeup after lag");

    fs::remove_dir_all(root).expect("remove test root");
}

#[tokio::test]
async fn a_closed_filesystem_ends_the_subscription() {
    let (file_system, root) = open_filesystem().await;
    let mut changes = file_system
        .subscribe_metadata_changes()
        .expect("embedded root");

    drop(file_system);

    assert!(
        timeout(Duration::from_secs(5), changes.recv())
            .await
            .expect("closed channel reports")
            .is_err()
    );

    fs::remove_dir_all(root).expect("remove test root");
}

#[tokio::test]
async fn received_metadata_wakes_content_changes() {
    let (source, source_root) = open_filesystem().await;
    let replica_root = root();
    let replica = FileSystem::open(&replica_root, 8_u8)
        .await
        .expect("open replica");
    source
        .client()
        .write("notes.txt", b"content")
        .await
        .expect("write");
    let mut changes = replica.content_changes().await.expect("subscribe");
    assert!(
        timeout(Duration::from_millis(100), changes.changed())
            .await
            .is_err(),
        "only a new commit wakes the subscriber"
    );

    Box::pin(exchange_metadata(&source, 7, &replica, 8)).await;

    assert!(
        timeout(Duration::from_secs(5), changes.changed())
            .await
            .expect("received metadata wakeup")
    );
    fs::remove_dir_all(source_root).expect("remove source");
    fs::remove_dir_all(replica_root).expect("remove replica");
}
