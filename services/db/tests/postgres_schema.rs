#![cfg(feature = "postgres")]

use std::env;

use db::NetworkDatabase;

#[tokio::test]
#[ignore = "requires OF_TEST_POSTGRES_URL for a disposable PostgreSQL database"]
async fn postgres_reconnect_validates_current_schema() {
    let url = env::var("OF_TEST_POSTGRES_URL").expect("set disposable PostgreSQL URL");
    NetworkDatabase::connect(&url)
        .await
        .expect("initialize current PostgreSQL schema");
    NetworkDatabase::connect(&url)
        .await
        .expect("reopen current PostgreSQL schema");
}
