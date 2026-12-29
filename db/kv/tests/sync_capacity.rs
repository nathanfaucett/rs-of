#![cfg(all(target_os = "linux", feature = "redb", feature = "sync"))]

#[path = "sync_capacity_support/mod.rs"]
mod support;

use core::{future::ready, time::Duration};
use std::{collections::BTreeMap, fs, io, path::Path, sync::Arc};

use ofdb_kv::{Database, JsonNumber, JsonValue, KvInvalidation, SyncConfig, SyncRole, Value};
use tokio::time::timeout;
use uuid::{NoContext, Timestamp, Uuid};

use support::{MeasuredTransport, Metrics, ascii_payload, storage_kv_config};

fn json_value(tag: &str, rev: i64, payload_len: usize) -> Value {
    let mut map = BTreeMap::new();
    map.insert("tag".to_owned(), JsonValue::String(tag.to_owned()));
    map.insert("rev".to_owned(), JsonValue::Number(JsonNumber::from(rev)));
    map.insert(
        "body".to_owned(),
        JsonValue::String(ascii_payload(tag, payload_len)),
    );
    Value::Json(JsonValue::Object(map))
}

async fn seed_kv(database: &Database) {
    let client = database.client();
    for index in 0..96usize {
        let key = format!("key-{index:04}");
        let value = if index.is_multiple_of(2) {
            json_value(&format!("init-{index:04}"), 0, 960)
        } else {
            Value::Text(ascii_payload(&format!("init-{index:04}"), 1024))
        };
        client.set(&key, value, None).await.expect("seed key");
    }
    for step in 0..192usize {
        let index = step % 96;
        let rev = i64::try_from(step / 96 + 1).expect("rev fits i64");
        let key = format!("key-{index:04}");
        let value = if index.is_multiple_of(2) {
            json_value(&format!("upd-{index:04}-r{rev}"), rev, 960)
        } else {
            Value::Text(ascii_payload(&format!("upd-{index:04}-r{rev}"), 1024))
        };
        client.set(&key, value, None).await.expect("update key");
    }
    for index in 0..24usize {
        client
            .delete(&format!("key-{index:04}"))
            .await
            .expect("delete key");
    }
    for index in 0..8usize {
        let key = format!("key-{index:04}");
        client
            .set(
                &key,
                Value::Text(ascii_payload(&format!("recreated-{index:04}"), 1024)),
                None,
            )
            .await
            .expect("recreate deleted key");
    }
}

async fn run_kv_exchange(
    left: &Database,
    left_dir: &Path,
    left_inv: &[KvInvalidation],
    left_cfg: SyncConfig,
    right: &Database,
    right_dir: &Path,
    right_inv: &[KvInvalidation],
    right_cfg: SyncConfig,
) -> (
    (Result<(), SyncError<io::Error>>, Arc<Metrics>),
    (Result<(), SyncError<io::Error>>, Arc<Metrics>),
) {
    let max_frame = left_cfg.max_frame_bytes.max(right_cfg.max_frame_bytes);
    let (l_tx, l_m, r_tx, r_m) = MeasuredTransport::pair(left_dir, right_dir, max_frame, true);
    let (l_res, r_res) = timeout(Duration::from_secs(30), async {
        let left_fut = async move {
            let mut l_tx = l_tx;
            let result = Box::pin(left.exchange_history_selected(
                &mut l_tx,
                SyncRole::Initiator,
                left_cfg,
                left_inv,
                || ready(Ok(())),
            ))
            .await;
            drop(l_tx);
            result
        };
        let right_fut = async move {
            let mut r_tx = r_tx;
            let result = Box::pin(right.exchange_history_selected(
                &mut r_tx,
                SyncRole::Responder,
                right_cfg,
                right_inv,
                || ready(Ok(())),
            ))
            .await;
            drop(r_tx);
            result
        };
        tokio::join!(left_fut, right_fut)
    })
    .await
    .expect("KV exchange completes");
    ((l_res, l_m), (r_res, r_m))
}

#[tokio::test]
async fn a_recreated_key_survives_reopen_sync_and_replay_after_a_future_tombstone() {
    let source = Database::in_memory();
    let dir = tempfile::tempdir().expect("create Replica directory");
    let path = dir.path().join("target.redb");
    let target = Database::open(&path).expect("open target");
    let config = storage_kv_config();
    let client = source.client();
    client.set("key", 1_i64, None).await.expect("seed source");
    let mut older = source
        .export_snapshots()
        .await
        .expect("export live history");
    client.delete("key").await.expect("delete source key");
    let mut tombstone = source.export_snapshots().await.expect("export tombstone");
    let (seconds, nanos) = Timestamp::now(NoContext).to_unix();
    let future = Uuid::new_v7(Timestamp::from_unix_time(seconds + 3_600, nanos, 0, 0));
    tombstone[0].key.id = kv_store::encode_document_id("key", future);
    source
        .import_snapshots(tombstone.clone())
        .await
        .expect("set source clock ahead");
    older.append(&mut tombstone);

    let exchange = async |target: &Database| {
        let ((left, _), (right, _)) = run_kv_exchange(
            &source,
            dir.path(),
            &[KvInvalidation::All],
            config,
            target,
            dir.path(),
            &[KvInvalidation::All],
            config,
        )
        .await;
        left.expect("exchange source history");
        right.expect("exchange target history");
    };
    Box::pin(exchange(&target)).await;
    assert_eq!(
        target.client().get("key").await.expect("read tombstone"),
        None
    );
    target
        .client()
        .set("key", 2_i64, None)
        .await
        .expect("recreate key");
    drop(target);

    let target = Database::open_existing(&path).expect("reopen target");
    let recreated = target
        .export_snapshots()
        .await
        .expect("read recreated history");
    let (_, generation) =
        kv_store::decode_document_id(&recreated[0].key.id).expect("decode generation");
    assert!(generation > future);
    assert_eq!(
        target
            .client()
            .get("key")
            .await
            .expect("read reopened value"),
        Some(Value::Integer(2))
    );
    Box::pin(exchange(&target)).await;
    for replica in [&source, &target] {
        replica
            .import_snapshots(older.clone())
            .await
            .expect("replay older history");
        assert_eq!(
            replica
                .client()
                .get("key")
                .await
                .expect("read winning value"),
            Some(Value::Integer(2))
        );
        assert_eq!(
            replica
                .export_snapshots()
                .await
                .expect("export winning history"),
            recreated
        );
    }
}

#[tokio::test]
#[allow(clippy::large_futures, reason = "public history exchange")]
async fn bounded_frames_restore_large_documents_and_tombstones_across_pages() {
    let left_dir = tempfile::tempdir().expect("source directory");
    let right_dir = tempfile::tempdir().expect("destination directory");
    let left = Database::open(left_dir.path().join("left.redb")).expect("source");
    let right = Database::open(right_dir.path().join("right.redb")).expect("destination");
    let value = Value::Text(ascii_payload("large", 1_600 * 1024));
    left.client()
        .set("large", value.clone(), None)
        .await
        .expect("supported value");
    let error = left
        .client()
        .set("large", Value::Blob(vec![0; 2 * 1024 * 1024]), None)
        .await
        .expect_err("a native change must fit the declared capacity");
    assert!(matches!(
        error,
        ofdb_kv::Error::Storage {
            kind: ofdb_kv::ErrorKind::Capacity,
            ..
        }
    ));
    assert_eq!(
        left.client().get("large").await.expect("original value"),
        Some(value)
    );
    for key in ["a", "b", "c", "d", "e"] {
        left.client()
            .set(key, true, None)
            .await
            .expect("small local write");
    }
    left.client().delete("c").await.expect("delete");
    let config = SyncConfig {
        max_inventory_entries: 2,
        ..storage_kv_config()
    };
    let ((l, metrics), (r, _)) = run_kv_exchange(
        &left,
        left_dir.path(),
        &[KvInvalidation::All],
        config,
        &right,
        right_dir.path(),
        &[KvInvalidation::All],
        config,
    )
    .await;
    l.expect("sender completes across frame and range boundaries");
    r.expect("receiver completes across frame and range boundaries");
    assert_eq!(metrics.max_frame_bytes(), config.max_frame_bytes as u64);
    assert_eq!(
        left.export_snapshots().await.expect("source"),
        right.export_snapshots().await.expect("destination")
    );
    assert_eq!(right.client().get("c").await.expect("tombstone"), None);
}
