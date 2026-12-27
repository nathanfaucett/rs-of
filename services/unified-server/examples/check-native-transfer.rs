use std::env;

use ofdb_kv::{Database as KvDatabase, Value};
use ofdb_sql::{Database, Row};

fn sized_value(prefix: &str, bytes: usize) -> String {
    const ALPHABET: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut state = 0xcbf2_9ce4_8422_2325_u64;
    for byte in prefix.bytes() {
        state ^= u64::from(byte);
        state = state.wrapping_mul(0x0100_0000_01b3);
    }
    if state == 0 {
        state = 0x9e37_79b9_7f4a_7c15;
    }
    let mut value = String::with_capacity(bytes);
    value.push_str(prefix);
    value.push(':');
    while value.len() < bytes {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let idx = usize::from(u8::try_from(state % (ALPHABET.len() as u64)).expect("fits u8"));
        value.push(char::from(ALPHABET[idx]));
    }
    value.truncate(bytes);
    value
}

async fn sql_write_sized(path: String, mut args: impl Iterator<Item = String>) {
    let database = Database::open_existing(path).expect("open offline SQL Replica");
    let prefix = args.next().expect("SQL prefix");
    let bytes: usize = args
        .next()
        .expect("SQL byte length")
        .parse()
        .expect("valid byte length");
    assert!(
        prefix
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    );
    let value = sized_value(&prefix, bytes);
    database
        .client()
        .execute_sql(
            &format!(
                "CREATE TABLE IF NOT EXISTS acceptance (value TEXT PRIMARY KEY); \
                 INSERT INTO acceptance VALUES ('{value}')"
            ),
            None,
        )
        .await
        .expect("write sized offline SQL row");
}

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
        "sql-write-sized" => sql_write_sized(path, args).await,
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
        "kv-write-sized" => {
            let database = KvDatabase::open(path).expect("open offline KV Replica");
            let key = args.next().expect("KV key");
            let bytes: usize = args
                .next()
                .expect("KV byte length")
                .parse()
                .expect("valid byte length");
            database
                .client()
                .set(&key, Value::Text(sized_value(&key, bytes)), None)
                .await
                .expect("write sized offline KV key");
        }
        "kv-reset" => {
            let database = KvDatabase::open(path).expect("open offline KV Replica");
            let key = args.next().expect("KV key");
            let value = args.next().expect("KV value");
            database.client().delete(&key).await.expect("delete KV key");
            database
                .client()
                .set(&key, Value::Text(value), None)
                .await
                .expect("reset KV key generation");
        }
        _ => panic!("unknown transfer command"),
    }
}
