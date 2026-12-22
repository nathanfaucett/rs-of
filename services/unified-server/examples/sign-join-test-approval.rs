use std::env;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use db::{Database, EmbeddedDatabase, Value};
use iroh::SecretKey;

#[tokio::main]
async fn main() {
    let mut args = env::args().skip(1);
    let root = args.next().expect("isolated receiving Node test root");
    let payload = args.next().expect("approval payload from Device API");
    let database = EmbeddedDatabase::open(root)
        .await
        .expect("open stopped test Node database");
    let setup =
        Database::open_shared(&database.storage(), "node-setup").expect("open test setup journal");
    let result = setup
        .client()
        .execute_sql("SELECT payload FROM node_setup WHERE name = 'join'", None)
        .await
        .expect("read test Join journal");
    let [Value::Text(payload_json)] = result[0].rows[0].values.as_slice() else {
        panic!("expected retained test Join journal");
    };
    let journal: String = serde_json::from_str(payload_json).expect("serialized Join journal");
    let journal: serde_json::Value = serde_json::from_str(&journal).expect("Join journal object");
    let key: [u8; 32] = serde_json::from_value(journal["key"].clone()).expect("test endpoint key");
    println!(
        "{}",
        URL_SAFE_NO_PAD.encode(
            SecretKey::from_bytes(&key)
                .sign(payload.as_bytes())
                .to_bytes()
        )
    );
}
