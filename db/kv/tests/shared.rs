#![cfg(feature = "redb")]

use std::fs;

use ofdb_kv::{Database, SharedHost, Value};

#[tokio::test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "test transactions are consumed by commit"
)]
async fn shared_kv_is_durable_isolated_and_retirement_preserves_other_namespaces() {
    let root = tempfile::tempdir().expect("host root");
    let path = root.path().join("unified.redb");
    let host = SharedHost::create(&path).expect("host");
    let first = Database::open_shared(&host, "first").expect("first store");
    let second = Database::open_shared(&host, "second").expect("second store");
    first
        .client()
        .set("same", Value::Text("first".into()), None)
        .await
        .expect("first value");
    second
        .client()
        .set("same", Value::Text("second".into()), None)
        .await
        .expect("second value");
    drop(first);
    drop(second);
    drop(host);
    let host = SharedHost::create(&path).expect("reopen host");
    let first = Database::open_shared(&host, "first").expect("retained store");
    let issued = Database::open_shared(&host, "first")
        .expect("shared lifecycle")
        .client();
    assert_eq!(
        issued.get("same").await.expect("retained value"),
        Some(Value::Text("first".into()))
    );
    let mut transaction = issued.transaction().await.expect("idle transaction");
    transaction
        .set("not-committed", Value::Integer(1), None)
        .await
        .expect("pending value");
    first
        .retire_and_remove()
        .await
        .expect("retire one namespace");
    issued.get("same").await.unwrap_err();
    assert!(transaction.commit().await.is_err());
    Database::open_shared(&host, "first").unwrap_err();
    assert_eq!(
        Database::open_shared(&host, "second")
            .expect("other store")
            .client()
            .get("same")
            .await
            .expect("other value"),
        Some(Value::Text("second".into()))
    );
    assert!(path.is_file());
    assert_eq!(fs::read_dir(root.path()).expect("layout").count(), 1);
}

#[cfg(feature = "sync")]
#[tokio::test]
async fn committed_keys_follow_named_tables_and_independent_checkpoints() {
    use ofdb_kv::KvInvalidation;

    let root = tempfile::tempdir().expect("store root");
    let host = SharedHost::in_memory().expect("host");
    let named =
        Database::open_with_table(root.path().join("named.redb"), "records").expect("named store");
    let first = Database::open_shared(&host, "first").expect("first store");
    let reopened = Database::open_shared(&host, "first").expect("same owner");
    let other = Database::open_shared(&host, "other").expect("other store");
    for (reader, writer) in [(&named, &named), (&first, &reopened)] {
        let mut caught_up = reader.sync_changes().expect("subscribe");
        let mut offline = reader.sync_changes().expect("subscribe");
        let initial = caught_up.pending();
        assert_eq!(
            reader.committed_invalidations(&initial),
            [KvInvalidation::All]
        );
        assert!(caught_up.acknowledge(&initial));
        let initial = offline.pending();
        assert!(offline.acknowledge(&initial));

        other
            .client()
            .set("unrelated", Value::Integer(1), None)
            .await
            .expect("other table");
        assert!(
            reader
                .committed_invalidations(&caught_up.pending())
                .is_empty()
        );
        let client = writer.client();
        client
            .set("é/雪", Value::Integer(1), None)
            .await
            .expect("commit");
        let first = caught_up.pending();
        assert!(matches!(
            first.invalidations(),
            [btree::StorageInvalidation::Key { table, .. }] if table == "records" || table.ends_with(":kv")
        ));
        let changes = reader.committed_invalidations(&first);
        assert!(
            matches!(changes.as_slice(), [KvInvalidation::Generation { key, .. }] if key == "é/雪")
        );
        client
            .set("later", Value::Integer(2), None)
            .await
            .expect("later commit");
        assert!(caught_up.acknowledge(&first));
        assert!(!offline.acknowledge(&first));
        assert!(matches!(
            reader.committed_invalidations(&caught_up.pending()).as_slice(),
            [KvInvalidation::Generation { key, .. }] if key == "later"
        ));
        assert_eq!(reader.committed_invalidations(&offline.pending()).len(), 2);
    }
}
