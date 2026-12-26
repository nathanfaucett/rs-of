#![cfg(feature = "postgres-wire")]

use std::{future::pending, io, net::SocketAddr};

use ofdb_sql::{Database, SharedHost};
use tokio::{net::TcpListener, task::JoinHandle};
use tokio_postgres::{Client, NoTls, SimpleQueryMessage, error::SqlState};

struct Service {
    address: SocketAddr,
    task: JoinHandle<io::Result<()>>,
}

impl Service {
    async fn start() -> Self {
        let host = SharedHost::in_memory().expect("Redb host");
        let database = Database::open_shared(&host, "wire").expect("open database");
        let local = database.client();
        local
            .execute_sql(
                "CREATE TABLE entries (id BIGINT PRIMARY KEY, title TEXT, rating FLOAT)",
                None,
            )
            .await
            .expect("create schema through the SQL facade");
        local
            .execute_sql(
                "INSERT INTO entries (id, title, rating) VALUES (1, 'first', 2.5)",
                None,
            )
            .await
            .expect("seed through the SQL facade");
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test listener");
        let address = listener.local_addr().expect("get listener address");
        let task = tokio::spawn(database.serve_postgres_wire(listener, pending()));
        Self { address, task }
    }

    async fn connect(&self) -> Client {
        let (client, connection) = tokio_postgres::connect(
            &format!(
                "host=127.0.0.1 port={} user=test dbname=ofdb sslmode=disable",
                self.address.port()
            ),
            NoTls,
        )
        .await
        .expect("connect over PostgreSQL wire");
        tokio::spawn(connection);
        client
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn query(client: &Client, sql: &str) {
    client
        .simple_query(sql)
        .await
        .expect("execute supported SQL");
}

async fn titles(client: &Client) -> Vec<String> {
    let mut titles = client
        .simple_query("SELECT title FROM entries")
        .await
        .expect("run SELECT")
        .into_iter()
        .filter_map(|message| match message {
            SimpleQueryMessage::Row(row) => {
                Some(row.get("title").expect("non-null title").to_owned())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    titles.sort_unstable();
    titles
}

async fn rejects(client: &Client, sql: &str, expected: &SqlState) {
    let error = client
        .simple_query(sql)
        .await
        .expect_err("reject unsupported or invalid SQL");
    assert_eq!(error.code(), Some(expected), "{sql}: {error}");
}

#[tokio::test]
async fn simple_query_reads_the_public_database() {
    let service = Service::start().await;
    let client = service.connect().await;

    let result = client
        .simple_query("SELECT id, title FROM entries")
        .await
        .expect("run SELECT");
    let [
        _,
        SimpleQueryMessage::Row(row),
        SimpleQueryMessage::CommandComplete(1),
    ] = result.as_slice()
    else {
        panic!("expected one row and SELECT 1");
    };
    assert_eq!(row.get("id"), Some("1"));
    assert_eq!(row.get("title"), Some("first"));
}

#[tokio::test]
async fn transactions_keep_a_snapshot_and_rollback_failed_blocks() {
    let service = Service::start().await;
    let client = service.connect().await;
    let writer = service.connect().await;

    query(&client, "BEGIN").await;
    assert_eq!(titles(&client).await, ["first"]);
    query(
        &writer,
        "INSERT INTO entries (id, title) VALUES (2, 'second')",
    )
    .await;
    assert_eq!(titles(&client).await, ["first"]);
    query(&client, "COMMIT").await;
    assert_eq!(titles(&client).await, ["first", "second"]);

    query(&client, "BEGIN").await;
    query(
        &client,
        "INSERT INTO entries (id, title) VALUES (3, 'discarded')",
    )
    .await;
    rejects(
        &client,
        "SAVEPOINT nested",
        &SqlState::FEATURE_NOT_SUPPORTED,
    )
    .await;
    rejects(
        &client,
        "SELECT title FROM entries",
        &SqlState::IN_FAILED_SQL_TRANSACTION,
    )
    .await;
    query(&client, "COMMIT").await;
    assert_eq!(titles(&client).await, ["first", "second"]);

    query(&client, "BEGIN").await;
    query(
        &client,
        "INSERT INTO entries (id, title) VALUES (3, 'discarded')",
    )
    .await;
    query(&client, "ROLLBACK").await;
    assert_eq!(titles(&client).await, ["first", "second"]);

    query(&client, "BEGIN").await;
    query(
        &client,
        "INSERT INTO entries (id, title) VALUES (3, 'discarded')",
    )
    .await;
    drop(client);
    assert_eq!(titles(&writer).await, ["first", "second"]);
}

#[tokio::test]
async fn failed_commit_preserves_the_facade_outcome_classification() {
    let service = Service::start().await;
    let first = service.connect().await;
    let second = service.connect().await;
    query(&first, "BEGIN").await;
    query(&second, "BEGIN").await;
    query(
        &first,
        "INSERT INTO entries (id, title) VALUES (2, 'winner')",
    )
    .await;
    query(
        &second,
        "INSERT INTO entries (id, title) VALUES (2, 'stale')",
    )
    .await;
    query(&first, "COMMIT").await;

    rejects(&second, "COMMIT", &SqlState::TRANSACTION_RESOLUTION_UNKNOWN).await;
    assert_eq!(titles(&second).await, ["first", "winner"]);
}

#[tokio::test]
async fn rejects_unsupported_sql_and_packets_before_mutation() {
    let service = Service::start().await;
    let client = service.connect().await;
    for sql in [
        "CREATE TABLE other (id BIGINT PRIMARY KEY)",
        "SELECT rating FROM entries",
        "SELECT title FROM entries FOR UPDATE",
        "INSERT INTO entries (id, title) VALUES (2, 'second'); SELECT title FROM entries",
        "INSERT INTO entries (id, rating) VALUES (2, 2.5)",
    ] {
        rejects(&client, sql, &SqlState::FEATURE_NOT_SUPPORTED).await;
    }
    assert_eq!(titles(&client).await, ["first"]);

    let error = client
        .prepare("SELECT title FROM entries")
        .await
        .expect_err("reject extended protocol");
    assert_eq!(error.code(), Some(&SqlState::FEATURE_NOT_SUPPORTED));

    let client = service.connect().await;
    let oversized = format!(
        "INSERT INTO entries (id, title) VALUES (2, '{}')",
        "x".repeat(16 * 1024)
    );
    rejects(&client, &oversized, &SqlState::PROGRAM_LIMIT_EXCEEDED).await;
    assert_eq!(titles(&service.connect().await).await, ["first"]);
}
