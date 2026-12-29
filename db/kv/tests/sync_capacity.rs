#![cfg(all(target_os = "linux", feature = "redb", feature = "sync"))]

#[path = "sync_capacity_support/mod.rs"]
mod support;

use core::{future::ready, time::Duration};
use std::{collections::BTreeMap, fs, io, path::Path, sync::Arc};

use ofdb_kv::{
    Database, JsonNumber, JsonValue, KvInvalidation, SyncConfig, SyncError, SyncRole, Value,
};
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
#[allow(
    clippy::large_futures,
    clippy::too_many_lines,
    reason = "one fixture covers initial, unchanged, single-edit, and offline-edit KV workloads"
)]
async fn bound_kv_workloads_measure_retained_wire_and_tombstone_costs() {
    let storage_cfg = storage_kv_config();
    let source_dir = tempfile::tempdir().expect("source dir");
    let peer_dir = tempfile::tempdir().expect("peer dir");
    let source_path = source_dir.path().join("source.kv.redb");
    let peer_path = peer_dir.path().join("peer.kv.redb");

    let source = Database::open(&source_path).expect("open source kv");
    seed_kv(&source).await;
    drop(source);

    // (1) Initial exchange from cold reopen into empty peer.
    let source = Database::open_existing(&source_path).expect("reopen source kv");
    let peer = Database::open(&peer_path).expect("open empty peer kv");
    let ((s_init, s_init_m), (p_init, p_init_m)) = run_kv_exchange(
        &source,
        source_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
        &peer,
        peer_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
    )
    .await;
    s_init.expect("source initial KV exchange");
    p_init.expect("peer initial KV exchange");
    let visible = peer.client().scan_all().await.expect("scan_all");
    assert_eq!(visible.len(), 80);
    let paged = peer.read_page(None, 200).await.expect("read_page");
    assert_eq!(paged.len(), 96);
    assert_eq!(
        paged.iter().filter(|(_, value)| value.is_none()).count(),
        16
    );
    assert_eq!(
        peer.export_snapshots().await.expect("peer snapshots"),
        source.export_snapshots().await.expect("source snapshots")
    );
    assert_eq!(s_init_m.stage_peak(), 0);
    assert_eq!(p_init_m.stage_peak(), 0);
    let initial_wire_bytes = s_init_m.wire_bytes();
    drop(source);
    drop(peer);

    // (2) Unchanged data: cold reopen + broad vs selected empty.
    let source = Database::open_existing(&source_path).expect("reopen source kv");
    let peer = Database::open_existing(&peer_path).expect("reopen peer kv");
    let source_wm_before = source.change_watermark();
    let peer_wm_before = peer.change_watermark();
    let ((broad_src, broad_src_m), (broad_peer, broad_peer_m)) = run_kv_exchange(
        &source,
        source_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
        &peer,
        peer_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
    )
    .await;
    broad_src.expect("unchanged broad source");
    broad_peer.expect("unchanged broad peer");
    assert!(
        broad_src_m.wire_bytes() < initial_wire_bytes / 4,
        "unchanged broad {} < initial/4 {}",
        broad_src_m.wire_bytes(),
        initial_wire_bytes / 4
    );
    assert_eq!(source.change_watermark(), source_wm_before);
    assert_eq!(peer.change_watermark(), peer_wm_before);
    assert_eq!(broad_src_m.stage_peak(), 0);
    assert_eq!(broad_peer_m.stage_peak(), 0);

    let ((e_s, e_s_m), (e_p, _)) = run_kv_exchange(
        &source,
        source_dir.path(),
        &[],
        storage_cfg,
        &peer,
        peer_dir.path(),
        &[],
        storage_cfg,
    )
    .await;
    e_s.expect("unchanged selected source");
    e_p.expect("unchanged selected peer");
    assert!(e_s_m.wire_bytes() < broad_src_m.wire_bytes());
    drop(source);
    drop(peer);

    // Clone converged stores before single-key edit comparison.
    let source_clone_dir = tempfile::tempdir().expect("source clone dir");
    let peer_clone_dir = tempfile::tempdir().expect("peer clone dir");
    let source_clone_path = source_clone_dir.path().join("source.kv.redb");
    let peer_clone_path = peer_clone_dir.path().join("peer.kv.redb");
    fs::copy(&source_path, &source_clone_path).expect("copy source kv");
    fs::copy(&peer_path, &peer_clone_path).expect("copy peer kv");

    // (3) One small edit after history growth: selected vs broad.
    let source = Database::open_existing(&source_path).expect("reopen source kv");
    let peer = Database::open_existing(&peer_path).expect("reopen peer kv");
    let mut sub = source.sync_changes().expect("subscribe source kv");
    let initial_work = sub.pending();
    sub.acknowledge(&initial_work);

    source
        .client()
        .set("key-0040", json_value("single-edit", 99, 960), None)
        .await
        .expect("single key update");
    let work = sub.pending();
    let invalidations = source.committed_invalidations(&work);
    let ((sel_s, sel_s_m), (sel_p, _)) = run_kv_exchange(
        &source,
        source_dir.path(),
        &invalidations,
        storage_cfg,
        &peer,
        peer_dir.path(),
        &[],
        storage_cfg,
    )
    .await;
    sel_s.expect("selected single edit source");
    sel_p.expect("selected single edit peer");
    sub.acknowledge(&work);

    let source_clone = Database::open_existing(&source_clone_path).expect("reopen source clone");
    let peer_clone = Database::open_existing(&peer_clone_path).expect("reopen peer clone");
    source_clone
        .client()
        .set("key-0040", json_value("single-edit", 99, 960), None)
        .await
        .expect("single key update on clone");
    let ((brd_s, brd_s_m), (brd_p, _)) = run_kv_exchange(
        &source_clone,
        source_clone_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
        &peer_clone,
        peer_clone_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
    )
    .await;
    brd_s.expect("broad single edit source");
    brd_p.expect("broad single edit peer");
    assert!(
        sel_s_m.wire_bytes() < brd_s_m.wire_bytes(),
        "selected {} < broad {}",
        sel_s_m.wire_bytes(),
        brd_s_m.wire_bytes()
    );
    assert!(
        brd_s_m.wire_bytes() < initial_wire_bytes / 3,
        "broad {} < initial/3 {}",
        brd_s_m.wire_bytes(),
        initial_wire_bytes / 3
    );
    drop(source_clone);
    drop(peer_clone);

    // (4) Independent offline edits including map/scalar updates, insert, delete, and recreate.
    source
        .client()
        .set("key-0042", json_value("src-map", 100, 256), None)
        .await
        .expect("source map update");
    source
        .client()
        .set("offline-src", Value::Text("from-source".into()), None)
        .await
        .expect("source insert");
    source
        .client()
        .delete("key-0045")
        .await
        .expect("source delete");
    peer.client()
        .set("offline-peer", Value::Text("from-peer".into()), None)
        .await
        .expect("peer insert");
    peer.client()
        .set("key-0043", Value::Text("peer-scalar".into()), None)
        .await
        .expect("peer scalar update");
    // Recreate a tombstoned key (key-0010 was deleted during seed_kv).
    peer.client()
        .set("key-0010", Value::Text("peer-recreated".into()), None)
        .await
        .expect("peer recreate deleted key");

    let ((off_s, _), (off_p, _)) = run_kv_exchange(
        &source,
        source_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
        &peer,
        peer_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
    )
    .await;
    off_s.expect("offline source");
    off_p.expect("offline peer");
    assert_eq!(
        source.client().scan_all().await.expect("source scan_all"),
        peer.client().scan_all().await.expect("peer scan_all")
    );
    assert_eq!(
        source.read_page(None, 200).await.expect("source read_page"),
        peer.read_page(None, 200).await.expect("peer read_page")
    );
    assert_eq!(
        source.export_snapshots().await.expect("source snapshots"),
        peer.export_snapshots().await.expect("peer snapshots")
    );
}

#[tokio::test]
#[allow(
    clippy::large_futures,
    clippy::too_many_lines,
    reason = "one test verifies KV frame, tombstone retention, generation reset, inventory, and session limits"
)]
async fn bound_kv_enforces_storage_frame_inventory_and_session_limits_and_recovers() {
    let storage_cfg = storage_kv_config();
    // Near 1 MiB wire frame (~1,150 KiB 62-symbol ASCII deflates to ~860 KiB) syncs cleanly.
    let near_left_dir = tempfile::tempdir().expect("near left dir");
    let near_right_dir = tempfile::tempdir().expect("near right dir");
    let near_left = Database::open(near_left_dir.path().join("left.kv.redb")).expect("near left");
    let near_right =
        Database::open(near_right_dir.path().join("right.kv.redb")).expect("near right");
    near_left
        .client()
        .set(
            "near",
            Value::Text(ascii_payload("near", 1_150 * 1024)),
            None,
        )
        .await
        .expect("seed near value");
    let ((l_res, l_m), (r_res, _)) = run_kv_exchange(
        &near_left,
        near_left_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
        &near_right,
        near_right_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
    )
    .await;
    l_res.expect("near-frame KV sender");
    r_res.expect("near-frame KV receiver");
    let near_max_frame = l_m.max_frame_bytes();
    assert!(
        near_max_frame > 750 * 1024 && near_max_frame <= storage_cfg.max_frame_bytes as u64,
        "near-bound KV frame should sit near 1 MiB after deflate, got {near_max_frame}"
    );
    assert_eq!(
        near_right.client().get("near").await.expect("get near"),
        Some(Value::Text(ascii_payload("near", 1_150 * 1024)))
    );

    // Beyond 1 MiB wire frame (~1,600 KiB 62-symbol ASCII deflates past 1 MiB) fails FrameTooLarge;
    // delete alone retains oversized generation; setting a new value creates a fresh UUIDv7
    // generation and recovers.
    let over_left_dir = tempfile::tempdir().expect("over left dir");
    let over_right_dir = tempfile::tempdir().expect("over right dir");
    let over_left = Database::open(over_left_dir.path().join("left.kv.redb")).expect("over left");
    let over_right =
        Database::open(over_right_dir.path().join("right.kv.redb")).expect("over right");
    over_left
        .client()
        .set(
            "oversized",
            Value::Text(ascii_payload("over", 1_600 * 1024)),
            None,
        )
        .await
        .expect("seed oversized value");
    let ((over_left_res, _), (over_right_res, _)) = run_kv_exchange(
        &over_left,
        over_left_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
        &over_right,
        over_right_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
    )
    .await;
    assert!(
        matches!(over_left_res, Err(SyncError::FrameTooLarge)),
        "expected FrameTooLarge, got {over_left_res:?}"
    );
    let _ = over_right_res.expect_err("over-limit receiver fails");
    // Local operations continue to work.
    assert!(
        over_left
            .client()
            .get("oversized")
            .await
            .expect("local get")
            .is_some()
    );
    over_left
        .client()
        .set("local-note", Value::Text("ok".into()), None)
        .await
        .expect("local set");
    assert_eq!(
        over_left
            .client()
            .scan_all()
            .await
            .expect("local scan")
            .len(),
        2
    );

    // Deleting alone keeps the 1.1 MiB tombstoned generation, so sync still fails FrameTooLarge.
    over_left
        .client()
        .delete("oversized")
        .await
        .expect("delete oversized");
    let ((del_l, _), (del_r, _)) = run_kv_exchange(
        &over_left,
        over_left_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
        &over_right,
        over_right_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
    )
    .await;
    assert!(
        matches!(del_l, Err(SyncError::FrameTooLarge)),
        "tombstoned oversized generation still fails FrameTooLarge, got {del_l:?}"
    );
    assert!(del_r.is_err());

    // Setting after delete creates a new generation and drops the oversized tombstoned one.
    over_left
        .client()
        .set("oversized", Value::Text("reset".into()), None)
        .await
        .expect("reset oversized key");
    let ((rst_l, _), (rst_r, _)) = run_kv_exchange(
        &over_left,
        over_left_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
        &over_right,
        over_right_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
    )
    .await;
    rst_l.expect("reset KV sender succeeds");
    rst_r.expect("reset KV receiver succeeds");
    assert_eq!(
        over_right
            .client()
            .get("oversized")
            .await
            .expect("get reset key"),
        Some(Value::Text("reset".into()))
    );

    // 3 live + 2 tombstoned keys (5 total) fail max_inventory_entries: 4 with FrameTooLarge.
    let inv_left_dir = tempfile::tempdir().expect("inv left dir");
    let inv_right_dir = tempfile::tempdir().expect("inv right dir");
    let inv_left = Database::open(inv_left_dir.path().join("left.kv.redb")).expect("inv left");
    let inv_right = Database::open(inv_right_dir.path().join("right.kv.redb")).expect("inv right");
    for index in 0..5usize {
        inv_left
            .client()
            .set(&format!("k-{index}"), Value::Text("v".into()), None)
            .await
            .expect("seed inv key");
    }
    for index in 0..2usize {
        inv_left
            .client()
            .delete(&format!("k-{index}"))
            .await
            .expect("delete inv key");
    }
    let inv_cfg = SyncConfig {
        max_inventory_entries: 4,
        ..storage_cfg
    };
    let ((inv_sender_res, _), (inv_receiver_res, _)) = run_kv_exchange(
        &inv_left,
        inv_left_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
        &inv_right,
        inv_right_dir.path(),
        &[KvInvalidation::All],
        inv_cfg,
    )
    .await;
    let _ = inv_sender_res.expect_err("sender fails on inventory entry cap");
    assert!(
        matches!(inv_receiver_res, Err(SyncError::FrameTooLarge)),
        "expected FrameTooLarge for inventory entry cap, got {inv_receiver_res:?}"
    );

    // Multi-key store with max_snapshots_per_batch: 1 and tight max_session_bytes commits first
    // batch, fails later with SessionTooLarge, keeps committed progress across reopen, stays
    // locally writable, and converges on reconnect with storage_kv_config().
    let ses_left_dir = tempfile::tempdir().expect("ses left dir");
    let ses_right_dir = tempfile::tempdir().expect("ses right dir");
    let ses_right_path = ses_right_dir.path().join("right.kv.redb");
    let ses_left = Database::open(ses_left_dir.path().join("left.kv.redb")).expect("ses left");
    let ses_right = Database::open(&ses_right_path).expect("ses right");
    for index in 0..3usize {
        ses_left
            .client()
            .set(
                &format!("batch-{index}"),
                Value::Text(ascii_payload(&format!("b-{index}"), 40 * 1024)),
                None,
            )
            .await
            .expect("seed batch key");
    }
    let tight_cfg = SyncConfig {
        max_snapshots_per_batch: 1,
        max_session_bytes: 90 * 1024,
        ..storage_cfg
    };
    let ((session_src_res, _), (session_dst_res, _)) = run_kv_exchange(
        &ses_left,
        ses_left_dir.path(),
        &[KvInvalidation::All],
        tight_cfg,
        &ses_right,
        ses_right_dir.path(),
        &[KvInvalidation::All],
        tight_cfg,
    )
    .await;
    let _ = session_src_res.expect_err("sender fails on tight session budget");
    assert!(
        matches!(session_dst_res, Err(SyncError::SessionTooLarge { .. })),
        "expected SessionTooLarge on later batch, got {session_dst_res:?}"
    );
    drop(ses_right);
    let ses_right = Database::open_existing(&ses_right_path).expect("reopen partial receiver");
    let committed_after_fail = ses_right
        .client()
        .scan_all()
        .await
        .expect("scan partial receiver");
    assert!(
        !committed_after_fail.is_empty() && committed_after_fail.len() < 3,
        "first batch committed and later batch rejected: len={}",
        committed_after_fail.len()
    );
    ses_right
        .client()
        .set("local-after-limit", Value::Text("kept".into()), None)
        .await
        .expect("partial receiver remains writable");
    let ((retry_src_res, _), (retry_dst_res, _)) = run_kv_exchange(
        &ses_left,
        ses_left_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
        &ses_right,
        ses_right_dir.path(),
        &[KvInvalidation::All],
        storage_cfg,
    )
    .await;
    retry_src_res.expect("reconnect source succeeds");
    retry_dst_res.expect("reconnect receiver succeeds");
    assert_eq!(
        ses_left.export_snapshots().await.expect("left snapshots"),
        ses_right.export_snapshots().await.expect("right snapshots")
    );
}
