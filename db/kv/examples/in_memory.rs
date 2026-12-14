use futures::executor::block_on;
use ofdb_kv::{Database, Value};

#[allow(
    clippy::significant_drop_tightening,
    reason = "commit consumes the transaction"
)]
fn main() {
    block_on(async {
        let database = Database::in_memory();
        let client = database.client();

        client
            .set("user:name", Value::Blob(b"Ada".to_vec()), None)
            .await
            .expect("set user name");
        assert_eq!(
            client.get("user:name").await.expect("get user name"),
            Some(Value::Blob(b"Ada".to_vec())),
        );

        let mut transaction = client.transaction().await.expect("begin transaction");
        transaction
            .set("user:greeting", Value::Blob(b"hello".to_vec()), None)
            .await
            .expect("set greeting in transaction");
        transaction.commit().await.expect("commit transaction");

        assert_eq!(
            client.scan_prefix("user:").await.expect("scan user keys"),
            vec![
                ("user:greeting".into(), Value::Blob(b"hello".to_vec())),
                ("user:name".into(), Value::Blob(b"Ada".to_vec())),
            ],
        );
    });
}
