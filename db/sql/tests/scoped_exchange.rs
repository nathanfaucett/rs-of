#![cfg(all(feature = "sql", feature = "validated-history", feature = "in-memory"))]

use core::{convert::Infallible, future::ready};
use std::sync::{Arc, Mutex};

use ofdb_sql::{
    Database, Value,
    history::{SessionConfig, SyncRole, SyncTransport},
};
use tokio::sync::mpsc::{Receiver, Sender, channel};

struct Pipe(Sender<Vec<u8>>, Receiver<Vec<u8>>);

impl SyncTransport for Pipe {
    type Error = Infallible;

    async fn send(&mut self, frame: Vec<u8>) -> Result<(), Infallible> {
        let _ = self.0.send(frame).await;
        Ok(())
    }

    async fn receive(&mut self) -> Result<Vec<u8>, Infallible> {
        Ok(self.1.recv().await.unwrap_or_default())
    }
}

async fn execute(db: &Database, sql: &str) -> Vec<Vec<Value>> {
    db.client()
        .execute_sql(sql, None)
        .await
        .expect("execute fixture SQL")
        .pop()
        .expect("one statement result")
        .rows
        .into_iter()
        .map(|row| row.values)
        .collect()
}

/// Each candidate view as `(table names, candidate count)`.
type Views = Arc<Mutex<Vec<(Vec<String>, usize)>>>;

async fn exchange(left: &Database, right: &Database) -> Vec<(Vec<String>, usize)> {
    let views = Views::default();
    let (left_tx, right_rx) = channel(64);
    let (right_tx, left_rx) = channel(64);
    let config = SessionConfig::default();
    let run = |db: Database, mut pipe: Pipe, role| {
        let config = config.clone();
        let views = Arc::clone(&views);
        async move {
            db.exchange_history(
                &mut pipe,
                &config,
                role,
                &["items", "other"],
                |_, _, _| Ok(()),
                move |view| {
                    views.lock().expect("record view").push((
                        view.tables.iter().map(|table| table.name.clone()).collect(),
                        view.candidates.len(),
                    ));
                    Ok(())
                },
                || ready(Ok(())),
            )
            .await
        }
    };
    let (left, right) = tokio::join!(
        run(left.clone(), Pipe(left_tx, left_rx), SyncRole::Initiator),
        run(right.clone(), Pipe(right_tx, right_rx), SyncRole::Responder),
    );
    left.expect("initiator exchange");
    right.expect("responder exchange");
    views.lock().expect("read views").clone()
}

async fn create_tables(db: &Database) {
    execute(
        db,
        "CREATE TABLE items (id TEXT PRIMARY KEY, body TEXT, note TEXT)",
    )
    .await;
    execute(db, "CREATE TABLE other (id TEXT PRIMARY KEY)").await;
}

#[tokio::test]
async fn scoped_exchange_accepts_chained_changes_to_one_row() {
    let left = Database::in_memory();
    let right = Database::in_memory();
    for db in [&left, &right] {
        create_tables(db).await;
    }
    execute(&left, "INSERT INTO items VALUES ('a', 'one', 'x')").await;
    exchange(&left, &right).await;
    for body in ["two", "three", "four"] {
        execute(&left, &format!("UPDATE items SET body = '{body}'")).await;
    }
    execute(&left, "UPDATE items SET note = NULL").await;
    execute(&left, "INSERT INTO items VALUES ('b', 'new', 'y')").await;
    execute(&left, "UPDATE items SET note = 'z' WHERE id = 'b'").await;
    exchange(&left, &right).await;
    assert_eq!(
        execute(&right, "SELECT id, body, note FROM items ORDER BY id").await,
        [
            vec![Value::from("a"), Value::from("four"), Value::Null],
            vec![Value::from("b"), Value::from("new"), Value::from("z")],
        ]
    );
}

#[tokio::test]
async fn scoped_exchange_validates_only_touched_rows_and_tables() {
    let left = Database::in_memory();
    let right = Database::in_memory();
    for db in [&left, &right] {
        create_tables(db).await;
    }
    execute(
        &left,
        "INSERT INTO items VALUES ('a', 'one', 'x'), ('b', 'one', 'x')",
    )
    .await;
    execute(&left, "INSERT INTO other VALUES ('o')").await;
    exchange(&left, &right).await;
    assert_eq!(exchange(&left, &right).await, []);
    execute(&left, "UPDATE items SET body = 'two' WHERE id = 'a'").await;
    let views = exchange(&left, &right).await;
    assert_ne!(views, []);
    for view in views {
        assert_eq!(view, (vec!["items".to_string()], 1));
    }
}

#[tokio::test]
async fn changed_rows_of_large_and_small_tables_are_sent_in_key_order() {
    let left = Database::in_memory();
    let right = Database::in_memory();
    for db in [&left, &right] {
        create_tables(db).await;
    }
    // `items` is large enough to be compared by range buckets and sorts before `other`.
    for id in 0..40 {
        execute(
            &left,
            &format!("INSERT INTO items VALUES ('{id}', 'one', 'x')"),
        )
        .await;
    }
    execute(&left, "INSERT INTO other VALUES ('o')").await;
    exchange(&left, &right).await;
    execute(&left, "UPDATE items SET body = 'two' WHERE id = '1'").await;
    execute(&left, "INSERT INTO other VALUES ('p')").await;

    exchange(&left, &right).await;

    assert_eq!(
        execute(&right, "SELECT id FROM other ORDER BY id").await,
        [vec![Value::from("o")], vec![Value::from("p")]]
    );
}
