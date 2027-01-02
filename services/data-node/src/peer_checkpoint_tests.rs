use std::{path::Path, sync::Arc};

use ofdb_sql::Database;
use ofdb_sql::history::{SyncKey, SyncSelection};

use super::PeerCheckpoint;

async fn open(path: &Path) -> Arc<Database> {
    let database = Database::open(path).expect("open Replica");
    database
        .client()
        .execute_sql(
            "CREATE TABLE IF NOT EXISTS notes (id TEXT PRIMARY KEY, body TEXT)",
            None,
        )
        .await
        .expect("create table");
    Arc::new(database)
}

async fn insert(database: &Database, id: &str) {
    database
        .client()
        .execute_sql(
            &format!("INSERT INTO notes (id, body) VALUES ('{id}', 'body')"),
            None,
        )
        .await
        .expect("insert row");
}

async fn selection(checkpoint: &mut PeerCheckpoint, database: &Arc<Database>) -> SyncSelection {
    checkpoint
        .begin(database, "notes", "peer")
        .await
        .expect("begin pass")
        .0
}

fn rows(selection: &SyncSelection) -> usize {
    let SyncSelection::Selected { tables, rows } = selection else {
        panic!("expected a selected pass, got {selection:?}");
    };
    assert!(
        tables.is_empty(),
        "no table is broadly selected: {tables:?}"
    );
    assert!(
        rows.iter()
            .all(|SyncKey::Row { table, .. }| table == "notes")
    );
    rows.len()
}

#[tokio::test]
async fn an_established_peer_selects_only_uncompleted_work() {
    let directory = tempfile::tempdir().expect("directory");
    let database = open(&directory.path().join("replica.redb")).await;
    let mut checkpoint = PeerCheckpoint::default();

    assert_eq!(
        selection(&mut checkpoint, &database).await,
        SyncSelection::All
    );
    checkpoint.complete();
    assert_eq!(rows(&selection(&mut checkpoint, &database).await), 0);
    checkpoint.complete();

    insert(&database, "one").await;
    assert_eq!(rows(&selection(&mut checkpoint, &database).await), 1);
    // The pass did not complete: a resumed session keeps the captured work.
    insert(&database, "two").await;
    assert_eq!(rows(&selection(&mut checkpoint, &database).await), 1);
    checkpoint.complete();
    assert_eq!(rows(&selection(&mut checkpoint, &database).await), 1);
    checkpoint.complete();
    assert_eq!(rows(&selection(&mut checkpoint, &database).await), 0);
}

#[tokio::test]
async fn a_reopened_replica_is_compared_in_full() {
    let directory = tempfile::tempdir().expect("directory");
    let path = directory.path().join("replica.redb");
    let database = open(&path).await;
    let mut checkpoint = PeerCheckpoint::default();
    selection(&mut checkpoint, &database).await;
    checkpoint.complete();
    drop(database);

    let database = open(&path).await;

    assert_eq!(
        selection(&mut checkpoint, &database).await,
        SyncSelection::All
    );
}
