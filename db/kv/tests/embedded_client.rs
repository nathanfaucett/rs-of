use futures::executor::block_on;
use ofdb_kv::Database;
use value::Value;

#[cfg(feature = "sync")]
#[test]
fn concurrent_edits_to_distinct_list_items_merge() {
    use value::JsonValue;

    block_on(async {
        let left = Database::in_memory();
        let right = Database::in_memory();
        let list = |a, b| {
            Value::Json(JsonValue::Array(vec![
                JsonValue::Bool(a),
                JsonValue::Bool(b),
            ]))
        };
        left.client()
            .set("list", list(false, false), None)
            .await
            .expect("create shared list");
        right
            .import_snapshots(left.export_snapshots().await.expect("export base"))
            .await
            .expect("restore base");
        left.client()
            .set("list", list(true, false), None)
            .await
            .expect("edit first item");
        right
            .client()
            .set("list", list(false, true), None)
            .await
            .expect("edit second item");
        let left_snapshot = left.export_snapshots().await.expect("export first edit");
        let right_snapshot = right.export_snapshots().await.expect("export second edit");
        left.import_snapshots(right_snapshot)
            .await
            .expect("merge second edit");
        right
            .import_snapshots(left_snapshot)
            .await
            .expect("merge first edit");
        for replica in [&left, &right] {
            assert_eq!(
                replica
                    .client()
                    .get("list")
                    .await
                    .expect("read merged list"),
                Some(list(true, true))
            );
        }
    });
}

#[test]
#[ignore = "embedded client integration test"]
fn embedded_client_owns_shared_storage_without_tokio() {
    block_on(async {
        let database = Database::in_memory();
        let client = database.client();
        let shared = database.client();
        let clone = client.clone();

        client
            .set("bytes", Value::Blob(vec![0, 255, 1]), None)
            .await
            .expect("write opaque bytes");
        assert_eq!(
            shared
                .get("bytes")
                .await
                .expect("database sees client write"),
            Some(Value::Blob(vec![0, 255, 1]))
        );
        assert_eq!(
            clone.get("bytes").await.expect("clone sees client write"),
            Some(Value::Blob(vec![0, 255, 1]))
        );
        shared
            .set("other", Value::Blob(vec![]), None)
            .await
            .expect("database write");
        assert_eq!(
            client.scan_all().await.expect("ordered scan"),
            vec![
                ("bytes".into(), Value::Blob(vec![0, 255, 1])),
                ("other".into(), Value::Blob(vec![]))
            ]
        );
        assert_eq!(
            client
                .scan_prefix("by")
                .await
                .expect("literal prefix")
                .len(),
            1
        );
        assert_eq!(
            client
                .scan("bytes", "other")
                .await
                .expect("exclusive upper bound")
                .len(),
            1
        );
        client.delete("missing").await.expect("delete missing key");
        assert_eq!(
            client.get("missing").await.expect("missing get succeeds"),
            None
        );
        client
            .set("expired", Value::Blob(vec![1]), Some(0))
            .await
            .expect("set past expiry");
        assert_eq!(
            client.get("expired").await.expect("expired get succeeds"),
            None
        );
    });
}

#[test]
#[ignore = "embedded transaction integration test"]
#[allow(
    clippy::significant_drop_tightening,
    reason = "test transactions are consumed by commit or rollback"
)]
fn client_transaction_commits_and_rolls_back_multiple_operations() {
    block_on(async {
        let database = Database::in_memory();
        let client = database.client();
        let mut transaction = client.transaction().await.expect("start transaction");
        transaction
            .set("first", Value::Blob(vec![1]), None)
            .await
            .expect("set first value");
        transaction
            .set("second", Value::Blob(vec![2]), None)
            .await
            .expect("set second value");
        assert_eq!(
            transaction.scan_all().await.expect("scan transaction"),
            vec![
                ("first".into(), Value::Blob(vec![1])),
                ("second".into(), Value::Blob(vec![2]))
            ]
        );
        transaction.rollback().await.expect("rollback transaction");
        assert_eq!(
            client.scan_all().await.expect("scan after rollback"),
            [] as [(String, ofdb_kv::Value); 0]
        );

        let mut transaction = client
            .transaction()
            .await
            .expect("start commit transaction");
        transaction
            .set("first", Value::Blob(vec![1]), None)
            .await
            .expect("set committed value");
        transaction.commit().await.expect("commit transaction");
        assert_eq!(
            client.get("first").await.expect("read committed value"),
            Some(Value::Blob(vec![1]))
        );
    });
}

#[test]
fn client_remains_usable_after_database_drop() {
    let client = {
        let database = Database::in_memory();
        database.client()
    };
    block_on(async {
        client
            .set("alive", Value::Blob(vec![7]), None)
            .await
            .expect("write after database drop");
        assert_eq!(
            client.get("alive").await.expect("read after database drop"),
            Some(Value::Blob(vec![7]))
        );
    });
}
