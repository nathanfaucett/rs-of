use std::env;

use ofdb_sql::{Database, Row};

#[tokio::main]
async fn main() {
    let mut args = env::args_os().skip(1);
    let path = args.next().expect("Replica path");
    let marker = args
        .next()
        .expect("expected SQL value")
        .into_string()
        .expect("UTF-8 SQL value");
    let database = Database::open_existing(path).expect("open transferred SQL Replica");
    let result = database
        .client()
        .execute_sql("SELECT value FROM acceptance", None)
        .await
        .expect("read transferred SQL row");
    assert_eq!(result[0].rows, vec![Row::from([marker.as_str()])]);
}
