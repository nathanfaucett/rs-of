use std::env;

use ofdb_kv::{Database as KvDatabase, Value};
use ofdb_sql::{Database, Row};

#[tokio::main]
async fn main() {
    let mut args = env::args().skip(1);
    let command = args.next().expect("transfer command");
    let path = args.next().expect("Replica path");
    match command.as_str() {
        "sql-check" => {
            let database = Database::open_existing(path).expect("open transferred SQL Replica");
            let result = database
                .client()
                .execute_sql("SELECT value FROM acceptance ORDER BY value", None)
                .await
                .expect("read transferred SQL rows");
            let mut values: Vec<_> = args.collect();
            values.sort();
            assert_eq!(
                result[0].rows,
                values
                    .iter()
                    .map(|value| Row::from([value.as_str()]))
                    .collect::<Vec<_>>()
            );
        }
        "sql-write" => {
            let database = Database::open_existing(path).expect("open offline SQL Replica");
            let marker = args.next().expect("SQL marker");
            assert!(
                marker
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            );
            database
                .client()
                .execute_sql(&format!("INSERT INTO acceptance VALUES ('{marker}')"), None)
                .await
                .expect("write offline SQL row");
        }
        "kv-check" => {
            let database = KvDatabase::open(path).expect("open transferred KV Replica");
            while let Some(key) = args.next() {
                let expected = args.next().expect("expected KV value");
                assert_eq!(
                    database
                        .client()
                        .get(&key)
                        .await
                        .expect("read transferred KV key"),
                    Some(Value::Text(expected))
                );
            }
        }
        "kv-write" => {
            let database = KvDatabase::open(path).expect("open offline KV Replica");
            let key = args.next().expect("KV key");
            let value = args.next().expect("KV value");
            database
                .client()
                .set(&key, Value::Text(value), None)
                .await
                .expect("write offline KV key");
        }
        _ => panic!("unknown transfer command"),
    }
}
