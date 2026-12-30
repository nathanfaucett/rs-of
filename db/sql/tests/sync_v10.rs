#![cfg(all(
    target_os = "linux",
    feature = "sql",
    feature = "redb",
    feature = "native-stage"
))]

#[path = "sync_capacity_support/mod.rs"]
mod support;

use core::{
    future::ready,
    pin::Pin,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use std::{
    fs, io,
    path::Path,
    sync::{Arc, Mutex},
};

use ofdb_sql::{
    Database, QueryParams, Value,
    history::{
        DEFAULT_MAX_FRAME_BYTES, RangeCursor, SessionConfig, SyncKey, SyncMessage, SyncReceiver,
        SyncRole, SyncSelection, SyncSender, SyncTransport, decode_frame,
    },
};
use tokio::{
    sync::mpsc::{Receiver, Sender, channel},
    time::timeout,
};
use uuid::Uuid;

use support::{MeasuredTransport, ascii_payload};

fn uuid_param(id: Uuid) -> QueryParams {
    QueryParams::Positional(vec![Value::Uuid(id)])
}

async fn seed_rows(db: &Database, count: usize, body_len: usize) -> Vec<Uuid> {
    let client = db.client();
    client
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY, body TEXT NOT NULL, rev INTEGER NOT NULL)",
            None,
        )
        .await
        .expect("create items");
    let mut ids = Vec::with_capacity(count);
    for batch_start in (0..count).step_by(100) {
        let end = (batch_start + 100).min(count);
        let values = (batch_start..end)
            .map(|i| format!("('{}', 0)", ascii_payload(&format!("r-{i:04}"), body_len)))
            .collect::<Vec<_>>()
            .join(",");
        let res = client
            .execute_sql(
                &format!("INSERT INTO items (body, rev) VALUES {values} RETURNING id"),
                None,
            )
            .await
            .expect("batch insert");
        for row in &res[0].rows {
            let Value::Uuid(id) = row.values[0] else {
                panic!("expected UUID id");
            };
            ids.push(id);
        }
    }
    ids
}

struct DuplexSlotTx(Sender<Vec<u8>>);
struct DuplexSlotRx(Receiver<Vec<u8>>);

impl SyncSender<io::Error> for DuplexSlotTx {
    fn send_frame<'a>(
        &'a mut self,
        frame: Vec<u8>,
    ) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send + 'a>> {
        Box::pin(async move {
            self.0
                .send(frame)
                .await
                .map_err(|_error| io::Error::from(io::ErrorKind::BrokenPipe))
        })
    }
}

impl SyncReceiver<io::Error> for DuplexSlotRx {
    fn receive_frame<'a>(
        &'a mut self,
    ) -> Pin<Box<dyn Future<Output = io::Result<Vec<u8>>> + Send + 'a>> {
        Box::pin(async move {
            self.0
                .recv()
                .await
                .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))
        })
    }
}

struct DuplexSlotTransport {
    tx: DuplexSlotTx,
    rx: DuplexSlotRx,
}

impl SyncTransport for DuplexSlotTransport {
    type Error = io::Error;

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        self.tx.send_frame(frame).await
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.rx.receive_frame().await
    }

    fn split_duplex(
        &mut self,
    ) -> Option<(
        &mut dyn SyncSender<Self::Error>,
        &mut dyn SyncReceiver<Self::Error>,
    )> {
        Some((&mut self.tx, &mut self.rx))
    }
}

struct WriteMidPull {
    inner: MeasuredTransport,
    writer: Database,
    fired: AtomicBool,
}

impl SyncTransport for WriteMidPull {
    type Error = io::Error;

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        if matches!(
            decode_frame(&frame),
            Ok(SyncMessage::TableRangeDigests { .. } | SyncMessage::RangeDigestsEnd { .. })
        ) && !self.fired.swap(true, Ordering::SeqCst)
        {
            self.writer
                .client()
                .execute_sql(
                    "INSERT INTO items (body, rev) VALUES ('concurrent-after-pin', 99)",
                    None,
                )
                .await
                .expect("concurrent write during pull");
        }
        self.inner.send(frame).await
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.inner.receive().await
    }
}

struct RecordingTransport {
    inner: MeasuredTransport,
    frames: Arc<Mutex<Vec<SyncMessage>>>,
    max_frame: usize,
}

impl SyncTransport for RecordingTransport {
    type Error = io::Error;

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        assert!(
            frame.len() <= self.max_frame,
            "frame {} exceeded {}",
            frame.len(),
            self.max_frame
        );
        if let Ok(msg) = decode_frame(&frame) {
            self.frames.lock().expect("frames lock").push(msg);
        }
        self.inner.send(frame).await
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.inner.receive().await
    }
}

async fn exchange_pair(
    left: &Database,
    left_dir: &Path,
    right: &Database,
    right_dir: &Path,
    cfg: &SessionConfig,
) -> (u64, u64, u64) {
    let (mut ltx, lm, mut rtx, rm) = MeasuredTransport::pair(left_dir, right_dir);
    let (lres, rres) = timeout(Duration::from_secs(60), async {
        tokio::join!(
            left.history_session()
                .exchange(&mut ltx, cfg, SyncRole::Initiator, || ready(Ok(()))),
            right
                .history_session()
                .exchange(&mut rtx, cfg, SyncRole::Responder, || ready(Ok(()))),
        )
    })
    .await
    .expect("exchange finishes");
    lres.expect("left ok");
    rres.expect("right ok");
    (
        lm.wire_bytes(),
        lm.max_frame_bytes().max(rm.max_frame_bytes()),
        lm.stage_peak().max(rm.stage_peak()),
    )
}

#[tokio::test]
async fn empty_selection_and_unchanged_500_rows_stay_minimal_without_staging() {
    let left_dir = tempfile::tempdir().expect("left dir");
    let right_dir = tempfile::tempdir().expect("right dir");
    let left = Database::open(left_dir.path().join("left.redb")).expect("left");
    let right = Database::open(right_dir.path().join("right.redb")).expect("right");
    let ids = seed_rows(&left, 500, 128).await;
    let cfg = SessionConfig::default();

    let (mut ltx, lm, mut rtx, rm) = MeasuredTransport::pair(left_dir.path(), right_dir.path());
    let empty = SyncSelection::Selected {
        tables: Vec::new(),
        rows: Vec::new(),
    };
    let (lres, rres) = tokio::join!(
        left.history_session().exchange_selected(
            &mut ltx,
            &cfg,
            SyncRole::Initiator,
            empty.clone(),
            || ready(Ok(()))
        ),
        right.history_session().exchange_selected(
            &mut rtx,
            &cfg,
            SyncRole::Responder,
            empty,
            || ready(Ok(()))
        ),
    );
    assert!(lres.expect("left empty").completed);
    assert!(rres.expect("right empty").completed);
    assert_eq!(lm.stage_peak(), 0);
    assert_eq!(rm.stage_peak(), 0);
    assert!(
        lm.wire_bytes() < 128,
        "empty selection wire bytes {} >= 128",
        lm.wire_bytes()
    );

    let (initial_wire, _, _) =
        exchange_pair(&left, left_dir.path(), &right, right_dir.path(), &cfg).await;
    let (unchanged_wire, _, unchanged_stage) =
        exchange_pair(&left, left_dir.path(), &right, right_dir.path(), &cfg).await;
    assert_eq!(unchanged_stage, 0);
    assert!(
        unchanged_wire < 2048,
        "unchanged 500-row wire bytes {unchanged_wire} >= 2048"
    );

    left.client()
        .execute_sql(
            "UPDATE items SET body = 'single-edit', rev = 1 WHERE id = $1",
            Some(&uuid_param(ids[250])),
        )
        .await
        .expect("single edit");
    let (mut ltx, lm, mut rtx, _) = MeasuredTransport::pair(left_dir.path(), right_dir.path());
    let (lres, rres) = tokio::join!(
        left.history_session()
            .exchange(&mut ltx, &cfg, SyncRole::Initiator, || ready(Ok(()))),
        right
            .history_session()
            .exchange(&mut rtx, &cfg, SyncRole::Responder, || ready(Ok(()))),
    );
    let lres = lres.expect("left edit");
    rres.expect("right edit");
    assert_eq!((lres.sent_changes, lres.sent_snapshots), (1, 0));
    assert!(
        lm.wire_bytes() < initial_wire / 4,
        "single-edit wire {} not much smaller than initial {}",
        lm.wire_bytes(),
        initial_wire
    );
    assert_eq!(
        left.history_revision().await.expect("left rev"),
        right.history_revision().await.expect("right rev")
    );
}

#[tokio::test]
async fn diverged_branches_converge_via_head_ancestors_without_full_history() {
    let left_dir = tempfile::tempdir().expect("left dir");
    let right_dir = tempfile::tempdir().expect("right dir");
    let left = Database::open(left_dir.path().join("left.redb")).expect("left");
    let right = Database::open(right_dir.path().join("right.redb")).expect("right");
    let ids = seed_rows(&left, 1, 256).await;
    let id = ids[0];
    let cfg = SessionConfig::default();

    for step in 0..80 {
        left.client()
            .execute_sql(
                &format!(
                    "UPDATE items SET body = '{}', rev = {step} WHERE id = $1",
                    ascii_payload(&format!("base-{step}"), 256)
                ),
                Some(&uuid_param(id)),
            )
            .await
            .expect("base update");
    }
    exchange_pair(&left, left_dir.path(), &right, right_dir.path(), &cfg).await;

    for step in 0..55 {
        left.client()
            .execute_sql(
                &format!(
                    "UPDATE items SET body = '{}', rev = {} WHERE id = $1",
                    ascii_payload(&format!("left-{step}"), 64),
                    100 + step
                ),
                Some(&uuid_param(id)),
            )
            .await
            .expect("left diverged update");
        right
            .client()
            .execute_sql(
                &format!(
                    "UPDATE items SET body = '{}', rev = {} WHERE id = $1",
                    ascii_payload(&format!("right-{step}"), 64),
                    200 + step
                ),
                Some(&uuid_param(id)),
            )
            .await
            .expect("right diverged update");
    }

    let left_frames = Arc::new(Mutex::new(Vec::new()));
    let (l_raw, _, mut r_raw, _) = MeasuredTransport::pair(left_dir.path(), right_dir.path());
    let mut ltx = RecordingTransport {
        inner: l_raw,
        frames: Arc::clone(&left_frames),
        max_frame: DEFAULT_MAX_FRAME_BYTES,
    };
    let (lres, rres) = tokio::join!(
        left.history_session()
            .exchange(&mut ltx, &cfg, SyncRole::Initiator, || ready(Ok(()))),
        right
            .history_session()
            .exchange(&mut r_raw, &cfg, SyncRole::Responder, || ready(Ok(()))),
    );
    let lres = lres.expect("left diverged ok");
    let rres = rres.expect("right diverged ok");
    assert!(
        left_frames
            .lock()
            .expect("frames")
            .iter()
            .any(|msg| matches!(msg, SyncMessage::HeadAncestors(_))),
        "diverged branches should negotiate HeadAncestors"
    );
    assert_eq!(lres.sent_snapshots, 0, "should delta-sync diverged row");
    assert_eq!(rres.sent_snapshots, 0, "should delta-sync diverged row");
    assert_eq!(
        left.history_revision().await.expect("left rev"),
        right.history_revision().await.expect("right rev")
    );
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "verifies snapshots, tombstones, and multi-frame deltas under a 4096-byte frame limit"
)]
async fn small_frame_chunks_snapshots_deltas_and_tombstones() {
    let left_dir = tempfile::tempdir().expect("left dir");
    let right_dir = tempfile::tempdir().expect("right dir");
    let left = Database::open(left_dir.path().join("left.redb")).expect("left");
    let right = Database::open(right_dir.path().join("right.redb")).expect("right");
    left.client()
        .execute_sql(
            "CREATE TABLE blobs (id UUID PRIMARY KEY, body TEXT NOT NULL)",
            None,
        )
        .await
        .expect("create blobs");
    let res = left
        .client()
        .execute_sql(
            &format!(
                "INSERT INTO blobs (body) VALUES ('{}') RETURNING id",
                ascii_payload("big-snap", 1_600 * 1024)
            ),
            None,
        )
        .await
        .expect("insert 1.6 MiB row");
    let Value::Uuid(big_id) = res[0].rows[0].values[0] else {
        panic!("expected UUID");
    };
    let del_res = left
        .client()
        .execute_sql(
            "INSERT INTO blobs (body) VALUES ('to-delete') RETURNING id",
            None,
        )
        .await
        .expect("insert del row");
    let Value::Uuid(del_id) = del_res[0].rows[0].values[0] else {
        panic!("expected UUID");
    };
    left.client()
        .execute_sql("DELETE FROM blobs WHERE id = $1", Some(&uuid_param(del_id)))
        .await
        .expect("delete row");

    let small_cfg = SessionConfig {
        max_frame_bytes: 4096,
        ..SessionConfig::default()
    };
    let frames = Arc::new(Mutex::new(Vec::new()));
    let (l_raw, _, mut r_raw, _) = MeasuredTransport::pair(left_dir.path(), right_dir.path());
    let mut ltx = RecordingTransport {
        inner: l_raw,
        frames: Arc::clone(&frames),
        max_frame: 4096,
    };
    let (left_snap, right_snap) = tokio::join!(
        left.history_session()
            .exchange(&mut ltx, &small_cfg, SyncRole::Initiator, || ready(Ok(()))),
        right
            .history_session()
            .exchange(&mut r_raw, &small_cfg, SyncRole::Responder, || ready(
                Ok(())
            )),
    );
    let left_snap = left_snap.expect("small-frame snapshot left");
    right_snap.expect("small-frame snapshot right");
    assert_eq!(left_snap.sent_tombstones, 1);
    assert!(
        frames
            .lock()
            .expect("frames")
            .iter()
            .any(|msg| matches!(msg, SyncMessage::TombstoneBatch(_)))
    );
    assert!(
        frames
            .lock()
            .expect("frames")
            .iter()
            .any(|msg| matches!(msg, SyncMessage::StateChunks(_)))
    );

    left.client()
        .execute_sql(
            &format!(
                "UPDATE blobs SET body = '{}' WHERE id = $1",
                ascii_payload("big-delta", 24 * 1024)
            ),
            Some(&uuid_param(big_id)),
        )
        .await
        .expect("update for multi-frame delta");
    let d_frames = Arc::new(Mutex::new(Vec::new()));
    let (l_raw, _, mut r_raw, _) = MeasuredTransport::pair(left_dir.path(), right_dir.path());
    let mut ltx = RecordingTransport {
        inner: l_raw,
        frames: Arc::clone(&d_frames),
        max_frame: 4096,
    };
    let (left_delta, right_delta) = tokio::join!(
        left.history_session()
            .exchange(&mut ltx, &small_cfg, SyncRole::Initiator, || ready(Ok(()))),
        right
            .history_session()
            .exchange(&mut r_raw, &small_cfg, SyncRole::Responder, || ready(
                Ok(())
            )),
    );
    let left_delta = left_delta.expect("small-frame delta left");
    right_delta.expect("small-frame delta right");
    assert_eq!(left_delta.sent_changes, 1);
    assert!(
        d_frames
            .lock()
            .expect("frames")
            .iter()
            .any(|msg| matches!(msg, SyncMessage::DeltaChunks(_)))
    );
    assert_eq!(
        left.history_revision().await.expect("left rev"),
        right.history_revision().await.expect("right rev")
    );
}

#[tokio::test]
async fn serve_pull_pins_snapshot_across_concurrent_write_and_resets_on_catalog_change() {
    let src_dir = tempfile::tempdir().expect("src dir");
    let dst_dir = tempfile::tempdir().expect("dst dir");
    let src = Database::open(src_dir.path().join("src.redb")).expect("src");
    let dst = Database::open(dst_dir.path().join("dst.redb")).expect("dst");
    let _ = seed_rows(&src, 4, 64).await;
    let pinned_rev = src.history_revision().await.expect("pinned rev");

    let (l_raw, _, mut r_raw, _) = MeasuredTransport::pair(src_dir.path(), dst_dir.path());
    let mut pull_tx = WriteMidPull {
        inner: l_raw,
        writer: src.clone(),
        fired: AtomicBool::new(false),
    };
    let cfg = SessionConfig::default();
    let (pull_res, recv_res) = timeout(Duration::from_secs(30), async {
        tokio::join!(
            src.history_session().serve_pull(&mut pull_tx, &cfg, None),
            dst.history_session()
                .exchange(&mut r_raw, &cfg, SyncRole::Initiator, || ready(Ok(()))),
        )
    })
    .await
    .expect("pinned pull finishes");
    let (_, served_rev, _) = pull_res.expect("serve_pull ok");
    recv_res.expect("recv ok");
    assert_eq!(served_rev, pinned_rev);
    assert_eq!(dst.history_revision().await.expect("dst rev"), pinned_rev);
    assert_ne!(src.history_revision().await.expect("src moved"), pinned_rev);

    // Resumable cursor resets cleanly when catalog changes between sessions.
    let mut src_cursor = RangeCursor::new("r", "dst", "all");
    let mut dst_cursor = RangeCursor::new("r", "src", "all");
    src_cursor.next_after = Some(SyncKey::Row {
        table: String::from("items"),
        row: Uuid::from_bytes([0xff; 16]),
    });
    dst_cursor.next_after = src_cursor.next_after.clone();
    src.client()
        .execute_sql("CREATE TABLE extra (id UUID PRIMARY KEY, note TEXT)", None)
        .await
        .expect("schema change");
    let (mut stx, _, mut dtx, _) = MeasuredTransport::pair(src_dir.path(), dst_dir.path());
    let (sres, dres) = tokio::join!(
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
    );
    assert!(sres.expect("resumable reset src").0.completed);
    assert!(dres.expect("resumable reset dst").completed);
    assert_eq!(
        dst.history_revision().await.expect("dst final"),
        src.history_revision().await.expect("src final")
    );
}

#[tokio::test]
async fn duplex_single_slot_transport_pipelines_bidirectional_sync() {
    let left_dir = tempfile::tempdir().expect("left dir");
    let right_dir = tempfile::tempdir().expect("right dir");
    let left = Database::open(left_dir.path().join("left.redb")).expect("left");
    let right = Database::open(right_dir.path().join("right.redb")).expect("right");
    let _ = seed_rows(&left, 16, 512).await;
    let cfg = SessionConfig::default();
    exchange_pair(&left, left_dir.path(), &right, right_dir.path(), &cfg).await;
    for i in 0..8 {
        left.client()
            .execute_sql(
                &format!(
                    "INSERT INTO items (body, rev) VALUES ('{}', 1)",
                    ascii_payload(&format!("dl-{i}"), 1024)
                ),
                None,
            )
            .await
            .expect("left insert");
        right
            .client()
            .execute_sql(
                &format!(
                    "INSERT INTO items (body, rev) VALUES ('{}', 2)",
                    ascii_payload(&format!("dr-{i}"), 1024)
                ),
                None,
            )
            .await
            .expect("right insert");
    }

    let (tx_lr, rx_lr) = channel(1);
    let (tx_rl, rx_rl) = channel(1);
    let mut ltx = DuplexSlotTransport {
        tx: DuplexSlotTx(tx_lr),
        rx: DuplexSlotRx(rx_rl),
    };
    let mut rtx = DuplexSlotTransport {
        tx: DuplexSlotTx(tx_rl),
        rx: DuplexSlotRx(rx_lr),
    };
    let (lres, rres) = timeout(Duration::from_secs(30), async {
        tokio::join!(
            left.history_session()
                .exchange(&mut ltx, &cfg, SyncRole::Initiator, || ready(Ok(()))),
            right
                .history_session()
                .exchange(&mut rtx, &cfg, SyncRole::Responder, || ready(Ok(()))),
        )
    })
    .await
    .expect("duplex sync finishes");
    lres.expect("left duplex");
    rres.expect("right duplex");
    assert_eq!(
        left.history_revision().await.expect("left rev"),
        right.history_revision().await.expect("right rev")
    );
}

#[tokio::test]
async fn database_over_64_mib_cold_restores_across_resumed_sessions() {
    let src_dir = tempfile::tempdir().expect("src dir");
    let dst_dir = tempfile::tempdir().expect("dst dir");
    let src = Database::open(src_dir.path().join("src.redb")).expect("src");
    let dst = Database::open(dst_dir.path().join("dst.redb")).expect("dst");
    src.client()
        .execute_sql(
            "CREATE TABLE big (id UUID PRIMARY KEY, body TEXT NOT NULL)",
            None,
        )
        .await
        .expect("create big");
    for i in 0..24 {
        src.client()
            .execute_sql(
                &format!(
                    "INSERT INTO big (body) VALUES ('{}')",
                    ascii_payload(&format!("chunk-{i:02}"), 3_800 * 1024)
                ),
                None,
            )
            .await
            .expect("insert 3.8 MiB row");
    }
    let src_size = fs::metadata(src_dir.path().join("src.redb"))
        .expect("src metadata")
        .len();
    assert!(
        src_size > 64 * 1024 * 1024,
        "expected source redb > 64 MiB, got {src_size}"
    );
    let expected_rev = src.history_revision().await.expect("src rev");
    let cfg = SessionConfig {
        max_page_rows: 4,
        max_page_bytes: 12 * 1024 * 1024,
        max_working_set_bytes: 16 * 1024 * 1024,
        max_session_bytes: 64 * 1024 * 1024,
        ..SessionConfig::default()
    };
    let mut src_cursor = RangeCursor::new("big-db", "dst", "all");
    let mut dst_cursor = RangeCursor::new("big-db", "src", "all");
    let mut rounds = 0usize;
    let mut total_wire = 0u64;
    loop {
        rounds += 1;
        assert!(rounds <= 10, "too many resume rounds");
        let (mut stx, sm, mut dtx, dm) = MeasuredTransport::pair(src_dir.path(), dst_dir.path());
        let (sres, dres) = timeout(Duration::from_secs(120), async {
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
        .expect("large resume round finishes");
        let (sres, rev) = sres.expect("serve_pull_resumable");
        let dres = dres.expect("exchange_resumable");
        assert_eq!(rev, expected_rev);
        assert!(sm.max_frame_bytes() <= DEFAULT_MAX_FRAME_BYTES as u64);
        assert!(dm.max_frame_bytes() <= DEFAULT_MAX_FRAME_BYTES as u64);
        total_wire = total_wire.saturating_add(sm.wire_bytes());
        if sres.completed && dres.completed {
            break;
        }
    }
    assert!(
        rounds >= 2,
        "expected multiple resumed sessions, got {rounds}"
    );
    assert!(
        total_wire > 64 * 1024 * 1024,
        "expected total wire > 64 MiB, got {total_wire}"
    );
    assert_eq!(dst.history_revision().await.expect("dst rev"), expected_rev);
    let rows = dst
        .client()
        .execute_sql("SELECT id FROM big", None)
        .await
        .expect("count restored rows");
    assert_eq!(rows[0].rows.len(), 24);
}

#[tokio::test]
async fn selected_rows_larger_than_a_page_on_one_side_only_converge() {
    let left_dir = tempfile::tempdir().expect("left dir");
    let right_dir = tempfile::tempdir().expect("right dir");
    let left = Database::open(left_dir.path().join("left.redb")).expect("left");
    let right = Database::open(right_dir.path().join("right.redb")).expect("right");
    let _ = seed_rows(&left, 1, 16).await;
    let cfg = SessionConfig {
        max_page_bytes: 4 * 1024,
        ..SessionConfig::default()
    };
    exchange_pair(&left, left_dir.path(), &right, right_dir.path(), &cfg).await;

    let mut rows = Vec::new();
    for i in 0..5 {
        let res = left
            .client()
            .execute_sql(
                &format!(
                    "INSERT INTO items (body, rev) VALUES ('{}', 1) RETURNING id",
                    ascii_payload(&format!("big-{i}"), 4 * 1024)
                ),
                None,
            )
            .await
            .expect("insert");
        let Value::Uuid(row) = res[0].rows[0].values[0] else {
            panic!("expected UUID id");
        };
        rows.push(SyncKey::Row {
            table: "items".into(),
            row,
        });
    }

    let (mut ltx, _, mut rtx, _) = MeasuredTransport::pair(left_dir.path(), right_dir.path());
    let (lres, rres) = timeout(Duration::from_secs(30), async {
        tokio::join!(
            left.history_session().exchange_selected(
                &mut ltx,
                &cfg,
                SyncRole::Initiator,
                SyncSelection::Selected {
                    tables: Vec::new(),
                    rows,
                },
                || ready(Ok(()))
            ),
            right.history_session().exchange_selected(
                &mut rtx,
                &cfg,
                SyncRole::Responder,
                SyncSelection::Selected {
                    tables: Vec::new(),
                    rows: Vec::new(),
                },
                || ready(Ok(()))
            ),
        )
    })
    .await
    .expect("selected exchange finishes");
    assert!(lres.expect("left selected").completed);
    assert!(rres.expect("right selected").completed);
    assert_eq!(
        left.history_revision().await.expect("left rev"),
        right.history_revision().await.expect("right rev")
    );
}

#[tokio::test]
async fn resumed_exchange_compares_every_row_when_one_side_lost_its_checkpoint() {
    let left_dir = tempfile::tempdir().expect("left dir");
    let right_dir = tempfile::tempdir().expect("right dir");
    let left = Database::open(left_dir.path().join("left.redb")).expect("left");
    let right = Database::open(right_dir.path().join("right.redb")).expect("right");
    let ids = seed_rows(&left, 8, 16).await;
    let cfg = SessionConfig::default();
    exchange_pair(&left, left_dir.path(), &right, right_dir.path(), &cfg).await;
    right
        .client()
        .execute_sql(
            "UPDATE items SET rev = 7 WHERE id = $1",
            Some(&uuid_param(ids[0])),
        )
        .await
        .expect("edit before the cursor");

    let mut left_cursor = RangeCursor::new("db", "right", "all");
    left_cursor.next_after = Some(SyncKey::Row {
        table: "items".into(),
        row: ids[6],
    });
    let mut right_cursor = RangeCursor::new("db", "left", "all");
    let (mut ltx, _, mut rtx, _) = MeasuredTransport::pair(left_dir.path(), right_dir.path());
    let (lres, rres) = tokio::join!(
        left.history_session().exchange_resumable(
            &mut ltx,
            &cfg,
            SyncRole::Initiator,
            SyncSelection::All,
            &mut left_cursor,
            || ready(Ok(())),
        ),
        right.history_session().exchange_resumable(
            &mut rtx,
            &cfg,
            SyncRole::Responder,
            SyncSelection::All,
            &mut right_cursor,
            || ready(Ok(())),
        ),
    );
    assert!(lres.expect("left resume").completed);
    assert!(rres.expect("right resume").completed);
    assert_eq!(
        left.history_revision().await.expect("left rev"),
        right.history_revision().await.expect("right rev")
    );
}
