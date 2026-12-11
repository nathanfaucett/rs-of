#![cfg(all(feature = "native", feature = "remote", feature = "server"))]

use std::{net::TcpListener, time::Duration};

use db::{adapters::RemoteDatabase, remote::RemoteDatabaseConfig};
use ofdb_sql::Database as SqlDatabase;
use tokio::{sync::watch, time::sleep};

#[tokio::test]
async fn remote_reconnect_validates_current_schema() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("reserve local port");
    let address = listener.local_addr().expect("local address");
    drop(listener);
    let database = SqlDatabase::in_memory();
    database
        .client()
        .execute_sql(
            "CREATE TABLE users (id UUID PRIMARY KEY, name TEXT)",
            None,
        )
        .await
        .expect("owner schema");
    let (stop, mut stopped) = watch::channel(false);
    let server_database = database.clone();
    let server = tokio::spawn(async move {
        server_database
            .serve_tcp(address, async move {
                let _ = stopped.changed().await;
            })
            .await
    });

    let config = RemoteDatabaseConfig {
        endpoint: format!("http://{address}"),
        ca_certificate: None,
        client_certificate: None,
        client_key: None,
        deadline_ms: 2_000,
    };
    let first = loop {
        match RemoteDatabase::connect(&config).await {
            Ok(database) => break database,
            Err(error) => {
                assert!(
                    !error.to_string().contains("Unsupported"),
                    "remote schema validation is unsupported: {error}"
                );
                sleep(Duration::from_millis(20)).await;
            }
        }
    };
    first
        .client()
        .execute_sql("SELECT * FROM users LIMIT 0", None)
        .await
        .expect("initialized owner schema");

    RemoteDatabase::connect(&config)
        .await
        .expect("reopen current remote schema");

    stop.send(true).expect("stop remote server");
    server
        .await
        .expect("join remote server")
        .expect("remote server shutdown");
}

#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "requires OF_TEST_POSTGRES_URL for a disposable PostgreSQL database"]
async fn postgres_reconnect_validates_current_schema() {
    let url = std::env::var("OF_TEST_POSTGRES_URL").expect("set disposable PostgreSQL URL");
    db::adapters::NetworkDatabase::connect(&url)
        .await
        .expect("initialize current PostgreSQL schema");
    db::adapters::NetworkDatabase::connect(&url)
        .await
        .expect("reopen current PostgreSQL schema");
}
