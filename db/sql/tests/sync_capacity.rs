#![cfg(all(
    target_os = "linux",
    feature = "sql",
    feature = "redb",
    feature = "native-stage"
))]

#[path = "sync_capacity_support/mod.rs"]
mod support;

use core::{future::ready, time::Duration};
use std::{fs, io, path::Path, sync::Arc};

use ofdb_sql::{
    Database, ErrorKind, QueryParams, Value,
    history::{
        DEFAULT_MAX_FRAME_BYTES, HistoryPublication, MAX_MESSAGE_BYTES, RangeCursor, SessionConfig,
        SyncError, SyncKey, SyncResult, SyncRole, SyncSelection,
    },
};
use tokio::time::timeout;
use uuid::Uuid;

use support::{MeasuredTransport, Metrics, ascii_payload, open_tmpfile_stats};

fn uuid_param(id: Uuid) -> QueryParams {
    QueryParams::Positional(vec![Value::Uuid(id)])
}

async fn seed_entries(
    database: &Database,
    inserts: usize,
    updates: usize,
    deletes: usize,
) -> Vec<Uuid> {
    let client = database.client();
    client
        .execute_sql(
            "CREATE TABLE entries (id UUID PRIMARY KEY, slug TEXT NOT NULL, body TEXT NOT NULL, revision INTEGER NOT NULL); \
             CREATE INDEX idx_entries_slug ON entries (slug)",
            None,
        )
        .await
        .expect("create entries schema");
    let mut ids = Vec::with_capacity(inserts);
    for index in 0..inserts {
        let slug = format!("slug-{index:04}");
        let body = ascii_payload(&format!("row-{index:04}"), 1024);
        let result = client
            .execute_sql(
                &format!(
                    "INSERT INTO entries (slug, body, revision) VALUES ('{slug}', '{body}', 0) RETURNING id"
                ),
                None,
            )
            .await
            .expect("insert entry");
        let Value::Uuid(id) = result[0].rows[0].values[0] else {
            panic!("expected UUID primary key");
        };
        ids.push(id);
    }
    for step in 0..updates {
        let index = step % inserts;
        let id = ids[index];
        let revision = step / inserts + 1;
        let body = ascii_payload(&format!("upd-{index:04}-r{revision}"), 1024);
        client
            .execute_sql(
                &format!("UPDATE entries SET body = '{body}', revision = {revision} WHERE id = $1"),
                Some(&uuid_param(id)),
            )
            .await
            .expect("update entry");
    }
    for &id in ids.iter().take(deletes) {
        client
            .execute_sql("DELETE FROM entries WHERE id = $1", Some(&uuid_param(id)))
            .await
            .expect("delete entry");
    }
    ids
}

async fn count_visible_rows(database: &Database) -> usize {
    let result = database
        .client()
        .execute_sql("SELECT id FROM entries", None)
        .await
        .expect("select entry ids");
    result[0].rows.len()
}

async fn visible_rows_sorted(database: &Database) -> Vec<String> {
    let result = database
        .client()
        .execute_sql(
            "SELECT id, slug, body, revision FROM entries ORDER BY id",
            None,
        )
        .await
        .expect("select visible entries");
    result[0]
        .rows
        .iter()
        .map(|row| format!("{row:?}"))
        .collect()
}

async fn run_selected(
    left: &Database,
    left_dir: &Path,
    left_sel: SyncSelection,
    right: &Database,
    right_dir: &Path,
    right_sel: SyncSelection,
    config: &SessionConfig,
) -> (
    (Result<SyncResult, SyncError<io::Error>>, Arc<Metrics>),
    (Result<SyncResult, SyncError<io::Error>>, Arc<Metrics>),
) {
    let (mut left_tx, left_metrics, mut right_tx, right_metrics) =
        MeasuredTransport::pair(left_dir, right_dir);
    let left_canonical = left_dir.canonicalize().expect("canonical left dir");
    let right_canonical = right_dir.canonicalize().expect("canonical right dir");
    let left_m = Arc::clone(&left_metrics);
    let right_m = Arc::clone(&right_metrics);
    let (left_res, right_res) = timeout(Duration::from_secs(30), async {
        tokio::join!(
            left.history_session().exchange_selected(
                &mut left_tx,
                config,
                SyncRole::Initiator,
                left_sel,
                || {
                    left_m.sample_stage(&left_canonical);
                    ready(Ok(()))
                },
            ),
            right.history_session().exchange_selected(
                &mut right_tx,
                config,
                SyncRole::Responder,
                right_sel,
                || {
                    right_m.sample_stage(&right_canonical);
                    ready(Ok(()))
                },
            ),
        )
    })
    .await
    .expect("selected exchange finishes");
    ((left_res, left_metrics), (right_res, right_metrics))
}

#[tokio::test]
#[allow(
    clippy::large_futures,
    clippy::too_many_lines,
    reason = "one fixture covers restore, initial, unchanged, single-edit, and offline-edit workloads"
)]
async fn bound_sql_workloads_measure_retained_wire_stage_and_tombstone_costs() {
    let source_dir = tempfile::tempdir().expect("source dir");
    let restored_dir = tempfile::tempdir().expect("restored dir");
    let peer_dir = tempfile::tempdir().expect("peer dir");
    let source_path = source_dir.path().join("source.redb");
    let restored_path = restored_dir.path().join("restored.redb");
    let peer_path = peer_dir.path().join("peer.redb");

    let source = Database::open(&source_path).expect("open source");
    let ids = seed_entries(&source, 64, 128, 16).await;
    let exported = source
        .export_history()
        .await
        .expect("export seeded history");
    let user_units = exported
        .iter()
        .filter(|unit| matches!(&unit.key, SyncKey::Row { table, .. } if table == "entries"))
        .count();
    assert_eq!(user_units, 64, "all 48 live + 16 tombstoned rows retained");
    assert!(
        exported.len() > user_units,
        "catalog units retained alongside user rows"
    );
    let source_revision = source.history_revision().await.expect("source revision");
    drop(source);

    // (1) Cold restore via serve_pull -> exchange.
    let source = Database::open_existing(&source_path).expect("reopen source for pull");
    let restored = Database::open(&restored_path).expect("open empty restored");
    let (mut pull_tx, pull_metrics, mut restore_tx, restore_metrics) =
        MeasuredTransport::pair(source_dir.path(), restored_dir.path());
    let restore_canonical = restored_dir
        .path()
        .canonicalize()
        .expect("canonical restored");
    let restore_m = Arc::clone(&restore_metrics);
    let default_cfg = SessionConfig::default();
    let (pull_res, restore_res) = timeout(Duration::from_secs(30), async {
        tokio::join!(
            source
                .history_session()
                .serve_pull(&mut pull_tx, &default_cfg, None),
            restored.history_session().exchange(
                &mut restore_tx,
                &default_cfg,
                SyncRole::Initiator,
                || {
                    restore_m.sample_stage(&restore_canonical);
                    ready(Ok(()))
                },
            ),
        )
    })
    .await
    .expect("cold restore completes");
    let (_, pulled_revision, _) = pull_res.expect("serve_pull succeeds");
    restore_res.expect("restore exchange succeeds");
    assert_eq!(pulled_revision, source_revision);
    assert_eq!(pull_metrics.stage_peak(), 0, "serve_pull does not stage");
    assert!(
        restore_metrics.stage_peak() > 0,
        "dedicated receiver stages via O_TMPFILE"
    );
    assert_eq!(count_visible_rows(&restored).await, 48);
    assert_eq!(
        restored
            .history_revision()
            .await
            .expect("restored revision"),
        source_revision
    );
    drop(pull_tx);
    drop(restore_tx);
    drop(restored);
    assert_eq!(
        fs::read_dir(source_dir.path()).expect("source dir").count(),
        1
    );
    assert_eq!(
        fs::read_dir(restored_dir.path())
            .expect("restored dir")
            .count(),
        1
    );
    assert_eq!(
        open_tmpfile_stats(&restore_canonical).1,
        0,
        "no open O_TMPFILE fds after drop"
    );

    // (2) Initial bound exchange into empty peer.
    let peer = Database::open(&peer_path).expect("open empty peer");
    let ((src_init, src_init_m), (peer_init, peer_init_m)) = run_selected(
        &source,
        source_dir.path(),
        SyncSelection::All,
        &peer,
        peer_dir.path(),
        SyncSelection::All,
        &SessionConfig::default(),
    )
    .await;
    src_init.expect("source initial exchange");
    let peer_init = peer_init.expect("peer initial exchange");
    assert!(peer_init.received_snapshots > 0);
    assert!(peer_init_m.stage_peak() > 0);
    assert_eq!(
        peer.export_history().await.expect("peer history"),
        source.export_history().await.expect("source history")
    );
    assert_eq!(fs::read_dir(peer_dir.path()).expect("peer dir").count(), 1);
    let initial_wire_bytes = src_init_m.wire_bytes();
    drop(source);
    drop(peer);

    // (3) Unchanged data: cold reopen both, broad vs selected empty.
    let source = Database::open_existing(&source_path).expect("reopen source");
    let peer = Database::open_existing(&peer_path).expect("reopen peer");
    let ((broad_src, broad_src_m), (broad_peer, broad_peer_m)) = run_selected(
        &source,
        source_dir.path(),
        SyncSelection::All,
        &peer,
        peer_dir.path(),
        SyncSelection::All,
        &SessionConfig::default(),
    )
    .await;
    let broad_src = broad_src.expect("unchanged broad source");
    let broad_peer = broad_peer.expect("unchanged broad peer");
    assert_eq!(broad_src.sent_snapshots, 0);
    assert_eq!(broad_src.sent_changes, 0);
    assert_eq!(broad_peer.received_snapshots, 0);
    assert_eq!(broad_peer.received_changes, 0);
    assert_eq!(broad_src_m.stage_peak(), 0);
    assert_eq!(broad_peer_m.stage_peak(), 0);
    assert!(
        broad_src_m.wire_bytes() < initial_wire_bytes / 4,
        "unchanged broad {} should be < initial/4 {}",
        broad_src_m.wire_bytes(),
        initial_wire_bytes / 4
    );

    let ((empty_src, empty_src_m), (empty_peer, empty_peer_m)) = run_selected(
        &source,
        source_dir.path(),
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: Vec::new(),
        },
        &peer,
        peer_dir.path(),
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: Vec::new(),
        },
        &SessionConfig::default(),
    )
    .await;
    let empty_src = empty_src.expect("unchanged selected source");
    let empty_peer = empty_peer.expect("unchanged selected peer");
    assert_eq!(empty_src.sent_snapshots, 0);
    assert_eq!(empty_src.sent_changes, 0);
    assert_eq!(empty_peer.received_snapshots, 0);
    assert_eq!(empty_peer.received_changes, 0);
    assert_eq!(empty_src_m.stage_peak(), 0);
    assert_eq!(empty_peer_m.stage_peak(), 0);
    assert!(empty_src_m.wire_bytes() < broad_src_m.wire_bytes());
    drop(source);
    drop(peer);

    // Clone clean converged state for broad comparison of one small edit.
    let source_clone_dir = tempfile::tempdir().expect("source clone dir");
    let peer_clone_dir = tempfile::tempdir().expect("peer clone dir");
    let source_clone_path = source_clone_dir.path().join("source.redb");
    let peer_clone_path = peer_clone_dir.path().join("peer.redb");
    fs::copy(&source_path, &source_clone_path).expect("copy source");
    fs::copy(&peer_path, &peer_clone_path).expect("copy peer");

    // (4) One small edit after history growth: selected vs broad.
    let edited_id = ids[20];
    let edited_body = ascii_payload("single-edit", 1024);
    let source = Database::open_existing(&source_path).expect("reopen source for edit");
    let peer = Database::open_existing(&peer_path).expect("reopen peer for edit");
    let mut sub = source.sync_changes().expect("subscribe source changes");
    source
        .client()
        .execute_sql(
            &format!("UPDATE entries SET body = '{edited_body}', revision = 99 WHERE id = $1"),
            Some(&uuid_param(edited_id)),
        )
        .await
        .expect("single edit");
    let work = sub.pending();
    // ofdb-sql does not re-export StorageInvalidation, so SyncSelection::Selected uses edited_id directly.
    assert!(
        !work.invalidations().is_empty(),
        "single edit must record pending invalidation"
    );
    let ((sel_src, sel_src_m), (sel_peer, _)) = run_selected(
        &source,
        source_dir.path(),
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: vec![SyncKey::Row {
                table: "entries".into(),
                row: edited_id,
            }],
        },
        &peer,
        peer_dir.path(),
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: Vec::new(),
        },
        &SessionConfig::default(),
    )
    .await;
    let sel_src = sel_src.expect("selected single edit source");
    sel_peer.expect("selected single edit peer");
    sub.acknowledge(&work);
    assert_eq!(sel_src.sent_changes, 1);
    assert_eq!(sel_src.sent_snapshots, 0);

    let source_clone = Database::open_existing(&source_clone_path).expect("reopen source clone");
    let peer_clone = Database::open_existing(&peer_clone_path).expect("reopen peer clone");
    source_clone
        .client()
        .execute_sql(
            &format!("UPDATE entries SET body = '{edited_body}', revision = 99 WHERE id = $1"),
            Some(&uuid_param(edited_id)),
        )
        .await
        .expect("single edit on clone");
    let ((brd_src, brd_src_m), (brd_peer, _)) = run_selected(
        &source_clone,
        source_clone_dir.path(),
        SyncSelection::All,
        &peer_clone,
        peer_clone_dir.path(),
        SyncSelection::All,
        &SessionConfig::default(),
    )
    .await;
    let brd_src = brd_src.expect("broad single edit source");
    brd_peer.expect("broad single edit peer");
    assert_eq!(brd_src.sent_changes, 1);
    assert_eq!(brd_src.sent_snapshots, 0);
    let selected_wire_bytes = sel_src_m.wire_bytes();
    let broad_edit_wire_bytes = brd_src_m.wire_bytes();
    assert!(
        selected_wire_bytes < broad_edit_wire_bytes,
        "selected {selected_wire_bytes} < broad {broad_edit_wire_bytes}"
    );
    assert!(
        broad_edit_wire_bytes < initial_wire_bytes / 3,
        "broad edit {broad_edit_wire_bytes} < initial/3 {}",
        initial_wire_bytes / 3
    );
    drop(source_clone);
    drop(peer_clone);

    // (5) Independent offline edits with insert, update, and delete.
    let deleted_id = ids[25];
    let peer_updated_id = ids[30];
    source
        .client()
        .execute_sql(
            &format!(
                "INSERT INTO entries (slug, body, revision) VALUES ('offline-src', '{}', 1)",
                ascii_payload("offline-src", 512),
            ),
            None,
        )
        .await
        .expect("offline source insert");
    source
        .client()
        .execute_sql(
            &format!(
                "UPDATE entries SET body = '{}', revision = 100 WHERE id = $1",
                ascii_payload("src-update", 512),
            ),
            Some(&uuid_param(ids[21])),
        )
        .await
        .expect("offline source update");
    source
        .client()
        .execute_sql(
            "DELETE FROM entries WHERE id = $1",
            Some(&uuid_param(deleted_id)),
        )
        .await
        .expect("offline source delete");
    peer.client()
        .execute_sql(
            &format!(
                "INSERT INTO entries (slug, body, revision) VALUES ('offline-peer', '{}', 1)",
                ascii_payload("offline-peer", 512),
            ),
            None,
        )
        .await
        .expect("offline peer insert");
    peer.client()
        .execute_sql(
            &format!(
                "UPDATE entries SET body = '{}', revision = 101 WHERE id = $1",
                ascii_payload("peer-update", 512),
            ),
            Some(&uuid_param(peer_updated_id)),
        )
        .await
        .expect("offline peer update");
    let ((off_src, _), (off_peer, _)) = run_selected(
        &source,
        source_dir.path(),
        SyncSelection::All,
        &peer,
        peer_dir.path(),
        SyncSelection::All,
        &SessionConfig::default(),
    )
    .await;
    off_src.expect("offline reconcile source");
    off_peer.expect("offline reconcile peer");
    let source_rows = visible_rows_sorted(&source).await;
    let peer_rows = visible_rows_sorted(&peer).await;
    assert_eq!(source_rows, peer_rows);
    assert_eq!(source_rows.len(), 49);
    assert!(
        source_rows
            .iter()
            .all(|row| !row.contains(&deleted_id.to_string())),
        "deleted row must stay absent after merge"
    );
    assert_eq!(
        source.export_history().await.expect("source final history"),
        peer.export_history().await.expect("peer final history")
    );
}

#[tokio::test]
#[allow(
    clippy::large_futures,
    clippy::too_many_lines,
    reason = "one test verifies frame, session, pull, recovery, and guarded publication limits"
)]
async fn bound_sql_enforces_frame_and_session_limits_and_preserves_local_use_and_recovery() {
    // Near 1 MiB wire frame bound (~1,100 KiB 62-symbol ASCII deflates to ~820 KiB) syncs cleanly.
    let near_left_dir = tempfile::tempdir().expect("near left dir");
    let near_right_dir = tempfile::tempdir().expect("near right dir");
    let near_left = Database::open(near_left_dir.path().join("left.redb")).expect("near left");
    let near_right = Database::open(near_right_dir.path().join("right.redb")).expect("near right");
    near_left
        .client()
        .execute_sql(
            &format!(
                "CREATE TABLE blobs (id UUID PRIMARY KEY, body TEXT NOT NULL); \
                 INSERT INTO blobs (body) VALUES ('{}')",
                ascii_payload("near", 1_100 * 1024)
            ),
            None,
        )
        .await
        .expect("seed near-limit row");
    let ((left_res, left_m), (right_res, _)) = run_selected(
        &near_left,
        near_left_dir.path(),
        SyncSelection::All,
        &near_right,
        near_right_dir.path(),
        SyncSelection::All,
        &SessionConfig::default(),
    )
    .await;
    left_res.expect("near-bound sender succeeds");
    right_res.expect("near-bound receiver succeeds");
    let near_max_frame = left_m.max_frame_bytes();
    assert!(
        near_max_frame > 750 * 1024 && near_max_frame <= MAX_MESSAGE_BYTES as u64,
        "near-bound frame should sit near 1 MiB after deflate, got {near_max_frame}"
    );
    assert_eq!(
        near_right
            .client()
            .execute_sql("SELECT id FROM blobs", None)
            .await
            .expect("query near row")[0]
            .rows
            .len(),
        1
    );

    // Beyond 1 MiB single frame (~1,600 KiB) now syncs cleanly across multi-frame StateChunks,
    // while every wire frame stays <= DEFAULT_MAX_FRAME_BYTES. A > 4 MiB local write is rejected
    // upfront with ErrorKind::LimitExceeded before commit.
    let over_left_dir = tempfile::tempdir().expect("over left dir");
    let over_right_dir = tempfile::tempdir().expect("over right dir");
    let over_left = Database::open(over_left_dir.path().join("left.redb")).expect("over left");
    let over_right = Database::open(over_right_dir.path().join("right.redb")).expect("over right");
    over_left
        .client()
        .execute_sql(
            &format!(
                "CREATE TABLE blobs (id UUID PRIMARY KEY, body TEXT NOT NULL); \
                 INSERT INTO blobs (body) VALUES ('{}')",
                ascii_payload("over", 1_600 * 1024)
            ),
            None,
        )
        .await
        .expect("seed 1.6 MiB row");
    let ((over_left_res, over_left_m), (over_right_res, _)) = run_selected(
        &over_left,
        over_left_dir.path(),
        SyncSelection::All,
        &over_right,
        over_right_dir.path(),
        SyncSelection::All,
        &SessionConfig::default(),
    )
    .await;
    over_left_res.expect("1.6 MiB sender succeeds via multi-frame chunks");
    over_right_res.expect("1.6 MiB receiver succeeds via multi-frame chunks");
    assert!(
        over_left_m.max_frame_bytes() <= DEFAULT_MAX_FRAME_BYTES as u64,
        "wire frame exceeded DEFAULT_MAX_FRAME_BYTES: {}",
        over_left_m.max_frame_bytes()
    );
    assert_eq!(
        over_right
            .client()
            .execute_sql("SELECT id FROM blobs", None)
            .await
            .expect("query 1.6 MiB row")[0]
            .rows
            .len(),
        1
    );
    let err = over_left
        .client()
        .execute_sql(
            &format!(
                "INSERT INTO blobs (body) VALUES ('{}')",
                ascii_payload("too-big", 4 * 1024 * 1024 + 128)
            ),
            None,
        )
        .await
        .expect_err("> 4 MiB local write rejected");
    assert_eq!(err.kind, ErrorKind::LimitExceeded);
    over_left
        .client()
        .execute_sql(
            "INSERT INTO blobs (body) VALUES ('local-after-over-limit')",
            None,
        )
        .await
        .expect("sender remains locally writable");
    assert_eq!(
        over_left
            .client()
            .execute_sql("SELECT id FROM blobs", None)
            .await
            .expect("over-limit sender remains locally readable")[0]
            .rows
            .len(),
        2
    );
    over_right
        .client()
        .execute_sql(
            "CREATE TABLE local_notes (id UUID PRIMARY KEY, body TEXT NOT NULL); \
             INSERT INTO local_notes (body) VALUES ('ok')",
            None,
        )
        .await
        .expect("over-limit receiver remains locally usable");

    // Near vs beyond max_session_bytes on serve_pull with tombstones.
    let pull_src_dir = tempfile::tempdir().expect("pull src dir");
    let pull_dst_dir = tempfile::tempdir().expect("pull dst dir");
    let pull_src = Database::open(pull_src_dir.path().join("src.redb")).expect("pull src");
    pull_src
        .client()
        .execute_sql(
            "CREATE TABLE chunks (id UUID PRIMARY KEY, body TEXT NOT NULL)",
            None,
        )
        .await
        .expect("create chunks");
    let mut chunk_ids = Vec::new();
    for index in 0..8 {
        let result = pull_src
            .client()
            .execute_sql(
                &format!(
                    "INSERT INTO chunks (body) VALUES ('{}') RETURNING id",
                    ascii_payload(&format!("c-{index}"), 60 * 1024)
                ),
                None,
            )
            .await
            .expect("insert chunk");
        let Value::Uuid(id) = result[0].rows[0].values[0] else {
            panic!("expected UUID");
        };
        chunk_ids.push(id);
    }
    for &id in chunk_ids.iter().take(4) {
        pull_src
            .client()
            .execute_sql("DELETE FROM chunks WHERE id = $1", Some(&uuid_param(id)))
            .await
            .expect("tombstone chunk");
    }
    let ok_cfg = SessionConfig {
        max_session_bytes: 240 * 1024,
        ..SessionConfig::default()
    };
    let pull_ok_dst = Database::open(pull_dst_dir.path().join("ok.redb")).expect("pull ok dst");
    let (mut ptx, _, mut dtx, _) =
        MeasuredTransport::pair(pull_src_dir.path(), pull_dst_dir.path());
    let default_cfg = SessionConfig::default();
    let (p_res, d_res) = timeout(Duration::from_secs(30), async {
        tokio::join!(
            pull_src
                .history_session()
                .serve_pull(&mut ptx, &ok_cfg, None),
            pull_ok_dst.history_session().exchange(
                &mut dtx,
                &default_cfg,
                SyncRole::Initiator,
                || ready(Ok(())),
            ),
        )
    })
    .await
    .expect("pull within reclaimed limit finishes");
    p_res.expect("serve_pull succeeds at 240 KiB after tombstone pruning");
    d_res.expect("receiver succeeds");

    let tight_cfg = SessionConfig {
        max_session_bytes: 120 * 1024,
        ..SessionConfig::default()
    };
    let pull_tight_dst =
        Database::open(pull_dst_dir.path().join("tight.redb")).expect("pull tight dst");
    let (mut ptx, _, mut dtx, _) =
        MeasuredTransport::pair(pull_src_dir.path(), pull_dst_dir.path());
    let (err, recv_err) = timeout(Duration::from_secs(30), async {
        tokio::join!(
            pull_src
                .history_session()
                .serve_pull(&mut ptx, &tight_cfg, None),
            pull_tight_dst.history_session().exchange(
                &mut dtx,
                &default_cfg,
                SyncRole::Initiator,
                || ready(Ok(())),
            ),
        )
    })
    .await
    .expect("tight serve_pull finishes");
    let err = err.expect_err("serve_pull fails when live rows push wire bytes over limit");
    assert!(
        matches!(err, SyncError::SessionTooLarge { max, .. } if max == 120 * 1024),
        "expected SessionTooLarge on serve_pull, got {err:?}"
    );
    let _ = recv_err.expect_err("receiver stops after serve_pull abort");

    let tight_cfg = SessionConfig {
        max_session_bytes: 120 * 1024,
        ..SessionConfig::default()
    };

    // Bound exchange_selected fails with SessionTooLarge when cumulative wire bytes exceed
    // 120 KiB; existing local data remains intact and local reads/writes continue.
    let rec_dst_dir = tempfile::tempdir().expect("rec dst dir");
    let rec_dst = Database::open(rec_dst_dir.path().join("dst.redb")).expect("rec dst");
    rec_dst
        .client()
        .execute_sql(
            "CREATE TABLE local_only (id UUID PRIMARY KEY, body TEXT NOT NULL); \
             INSERT INTO local_only (body) VALUES ('keep-rec')",
            None,
        )
        .await
        .expect("seed rec_dst local_only");
    let rec_before_history = rec_dst
        .export_history()
        .await
        .expect("rec_dst history before");
    let (mut stx, _, mut rtx, _) = MeasuredTransport::pair(pull_src_dir.path(), rec_dst_dir.path());
    let (src_over, dst_over) = timeout(Duration::from_secs(30), async {
        tokio::join!(
            pull_src.history_session().exchange_selected(
                &mut stx,
                &default_cfg,
                SyncRole::Initiator,
                SyncSelection::All,
                || ready(Ok(())),
            ),
            rec_dst.history_session().exchange_selected(
                &mut rtx,
                &tight_cfg,
                SyncRole::Responder,
                SyncSelection::All,
                || ready(Ok(())),
            ),
        )
    })
    .await
    .expect("session-too-large exchange finishes");
    assert!(
        matches!(dst_over, Err(SyncError::SessionTooLarge { max, .. }) if max == 120 * 1024),
        "expected SessionTooLarge on receiver, got {dst_over:?}"
    );
    let _ = src_over.expect_err("sender fails on receiver budget");
    let rec_after_history = rec_dst
        .export_history()
        .await
        .expect("rec_dst history after");
    assert!(
        rec_before_history
            .iter()
            .all(|unit| rec_after_history.contains(unit)),
        "pre-existing rec_dst history must remain intact after SessionTooLarge"
    );
    let rec_local = rec_dst
        .client()
        .execute_sql("SELECT body FROM local_only", None)
        .await
        .expect("rec_dst local read succeeds");
    assert_eq!(rec_local[0].rows.len(), 1);
    assert_eq!(
        rec_local[0].rows[0].values[0],
        Value::Text("keep-rec".into())
    );
    rec_dst
        .client()
        .execute_sql("INSERT INTO local_only (body) VALUES ('after-limit')", None)
        .await
        .expect("rec_dst local write succeeds");
    let rec_local_after = rec_dst
        .client()
        .execute_sql("SELECT body FROM local_only ORDER BY body", None)
        .await
        .expect("rec_dst local read after write succeeds");
    assert_eq!(
        rec_local_after[0]
            .rows
            .iter()
            .map(|row| row.values[0].clone())
            .collect::<Vec<_>>(),
        vec![
            Value::Text("after-limit".into()),
            Value::Text("keep-rec".into())
        ]
    );
    // Destination and source reconcile cleanly under default budget.
    pull_src
        .client()
        .execute_sql(
            "INSERT INTO chunks (body) VALUES ('offline-after-limit')",
            None,
        )
        .await
        .expect("offline write after limit");
    let ((reconnect_src, _), (reconnect_dst, _)) = run_selected(
        &pull_src,
        pull_src_dir.path(),
        SyncSelection::All,
        &rec_dst,
        rec_dst_dir.path(),
        SyncSelection::All,
        &SessionConfig::default(),
    )
    .await;
    reconnect_src.expect("reconnect source succeeds");
    reconnect_dst.expect("reconnect destination succeeds");
    assert_eq!(
        rec_dst.export_history().await.expect("reconciled history"),
        pull_src.export_history().await.expect("source history")
    );

    // Guarded receive_publication over budget fails before commit, preserving existing data and
    // leaving no committed receipt.
    let pub_dst_dir = tempfile::tempdir().expect("pub dst dir");
    let pub_dst = Database::open(pub_dst_dir.path().join("pub.redb")).expect("pub dst");
    pub_dst
        .client()
        .execute_sql(
            "CREATE TABLE local_only (id UUID PRIMARY KEY, body TEXT NOT NULL); \
             INSERT INTO local_only (body) VALUES ('keep-pub')",
            None,
        )
        .await
        .expect("seed pub_dst local_only");
    let pub_before_history = pub_dst
        .export_history()
        .await
        .expect("pub_dst history before");
    let publication = HistoryPublication {
        operation: Uuid::now_v7(),
        expected: pub_dst.history_revision().await.expect("expected rev"),
        candidate: pull_src.history_revision().await.expect("candidate rev"),
    };
    let (mut p_tx, _, mut d_tx, _) =
        MeasuredTransport::pair(pull_src_dir.path(), pub_dst_dir.path());
    let (pub_src_res, pub_dst_res) = timeout(Duration::from_secs(30), async {
        tokio::join!(
            pull_src.history_session().exchange(
                &mut p_tx,
                &default_cfg,
                SyncRole::Initiator,
                || ready(Ok(())),
            ),
            pub_dst.history_session().receive_publication(
                &mut d_tx,
                &tight_cfg,
                Some(publication),
                || ready(Ok(())),
                || ready(Ok(())),
            ),
        )
    })
    .await
    .expect("guarded publication finishes");
    let _ = pub_src_res.expect_err("publication sender fails on receiver budget");
    assert!(
        matches!(pub_dst_res, Err(SyncError::SessionTooLarge { .. })),
        "expected SessionTooLarge on receive_publication, got {pub_dst_res:?}"
    );
    assert_eq!(
        pub_dst
            .export_history()
            .await
            .expect("pub_dst history after"),
        pub_before_history,
        "failed receive_publication must leave destination history intact"
    );
    let pub_local = pub_dst
        .client()
        .execute_sql("SELECT body FROM local_only", None)
        .await
        .expect("pub_dst local read succeeds");
    assert_eq!(pub_local[0].rows.len(), 1);
    assert_eq!(
        pub_local[0].rows[0].values[0],
        Value::Text("keep-pub".into())
    );
    assert!(
        !pub_dst
            .history_session()
            .publication_receipt(publication)
            .await
            .expect("check publication receipt"),
        "failed over-budget publication leaves no committed receipt"
    );
    assert!(
        !pub_dst
            .history_session()
            .resolve_publication(publication, || ready(Ok(())))
            .await
            .expect("resolve cancelled publication"),
        "over-budget publication resolves as not committed"
    );
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "covers one retained history across sync rounds"
)]
async fn large_manifest_converges_and_selected_rounds_send_only_pending_rows() {
    let source_dir = tempfile::tempdir().expect("source dir");
    let target_dir = tempfile::tempdir().expect("target dir");
    let source_path = source_dir.path().join("source.redb");
    let target_path = target_dir.path().join("target.redb");
    let source = Database::open(&source_path).expect("source");
    let target = Database::open(&target_path).expect("target");
    let table = format!("items_{}", "x".repeat(1024));
    let client = source.client();
    client
        .execute_sql(
            &format!("CREATE TABLE {table} (id UUID PRIMARY KEY, n INTEGER)"),
            None,
        )
        .await
        .expect("create table");
    for start in (0..1100).step_by(100) {
        let values = (start..start + 100)
            .map(|n| format!("({n})"))
            .collect::<Vec<_>>()
            .join(",");
        client
            .execute_sql(&format!("INSERT INTO {table} (n) VALUES {values}"), None)
            .await
            .expect("insert small rows");
    }
    client
        .execute_sql(&format!("DELETE FROM {table} WHERE n < 10"), None)
        .await
        .expect("retain tombstones");
    let manifest = source.history_manifest().await.expect("source manifest");
    assert!(1100 * table.len() > MAX_MESSAGE_BYTES);
    let config = SessionConfig {
        max_units_per_frame: 4096,
        ..SessionConfig::default()
    };
    let ((left, metrics), (right, _)) = run_selected(
        &source,
        source_dir.path(),
        SyncSelection::All,
        &target,
        target_dir.path(),
        SyncSelection::All,
        &config,
    )
    .await;
    left.expect("source exchange");
    right.expect("target exchange");
    assert!(
        metrics.manifest_wire_bytes() < (1100 * table.len() / 8) as u64,
        "interned discovery bytes {} should be far below raw manifest {}",
        metrics.manifest_wire_bytes(),
        1100 * table.len()
    );
    assert!(metrics.max_frame_bytes() <= MAX_MESSAGE_BYTES as u64);
    drop(target);
    let target = Database::open_existing(&target_path).expect("reopen target");
    assert_eq!(
        target.history_manifest().await.expect("target manifest"),
        manifest
    );
    let result = target
        .client()
        .execute_sql(&format!("SELECT n FROM {table}"), None)
        .await
        .expect("read synchronized rows");
    assert_eq!(result[0].rows.len(), 1090);

    let empty = SyncSelection::Selected {
        tables: Vec::new(),
        rows: Vec::new(),
    };
    let ((left, metrics), (right, _)) = run_selected(
        &source,
        source_dir.path(),
        empty.clone(),
        &target,
        target_dir.path(),
        empty.clone(),
        &config,
    )
    .await;
    assert_eq!(left.expect("unchanged source").sent_units, 0);
    assert_eq!(right.expect("unchanged target").sent_units, 0);
    assert_eq!(metrics.manifest_wire_bytes(), 0);

    let edited = client
        .execute_sql(&format!("SELECT id FROM {table} WHERE n = 50"), None)
        .await
        .expect("find row to edit");
    let Value::Uuid(row) = edited[0].rows[0].values[0] else {
        panic!("expected edited row ID");
    };
    client
        .execute_sql(
            &format!("UPDATE {table} SET n = 5000 WHERE id = $1"),
            Some(&uuid_param(row)),
        )
        .await
        .expect("single edit");
    let ((left, metrics), (right, _)) = run_selected(
        &source,
        source_dir.path(),
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: vec![SyncKey::Row { table, row }],
        },
        &target,
        target_dir.path(),
        empty,
        &config,
    )
    .await;
    let left = left.expect("source edit");
    assert_eq!((left.sent_changes, left.sent_snapshots), (1, 0));
    right.expect("target edit");
    assert!(metrics.manifest_wire_bytes() < 2048);
    assert_eq!(
        target.history_manifest().await.expect("target manifest"),
        source.history_manifest().await.expect("source manifest")
    );
}

#[tokio::test]
async fn resumable_cold_restore_converges_across_bounded_sessions() {
    let src_dir = tempfile::tempdir().expect("src dir");
    let dst_dir = tempfile::tempdir().expect("dst dir");
    let src = Database::open(src_dir.path().join("src.redb")).expect("src");
    let dst = Database::open(dst_dir.path().join("dst.redb")).expect("dst");
    let _ = seed_entries(&src, 48, 48, 8).await;
    let expected_rev = src.history_revision().await.expect("src rev");

    let cfg = SessionConfig {
        max_page_rows: 12,
        max_session_bytes: 48 * 1024,
        max_working_set_bytes: 64 * 1024,
        max_frame_bytes: 4096,
        ..SessionConfig::default()
    };
    let mut src_cursor = RangeCursor::new("res", "dst", "all");
    let mut dst_cursor = RangeCursor::new("res", "src", "all");
    let mut rounds = 0usize;
    loop {
        rounds += 1;
        assert!(rounds <= 20, "resumable restore did not converge in time");
        let (mut stx, sm, mut dtx, dm) = MeasuredTransport::pair(src_dir.path(), dst_dir.path());
        let (sres, dres) = timeout(Duration::from_secs(30), async {
            tokio::join!(
                src.history_session()
                    .serve_pull_resumable(&mut stx, &cfg, &mut src_cursor),
                dst.history_session().exchange_resumable(
                    &mut dtx,
                    &cfg,
                    SyncRole::Initiator,
                    SyncSelection::All,
                    &mut dst_cursor,
                    || ready(Ok(())),
                ),
            )
        })
        .await
        .expect("resumable round finishes");
        let (sres, rev) = sres.expect("serve_pull_resumable");
        let dres = dres.expect("exchange_resumable");
        assert_eq!(rev, expected_rev);
        assert!(sm.max_frame_bytes() <= 4096 && dm.max_frame_bytes() <= 4096);
        if sres.completed && dres.completed {
            break;
        }
    }
    assert!(
        rounds >= 2,
        "expected multiple resumed sessions, got {rounds}"
    );
    assert_eq!(dst.history_revision().await.expect("dst rev"), expected_rev);
    assert_eq!(count_visible_rows(&dst).await, 40);
}
