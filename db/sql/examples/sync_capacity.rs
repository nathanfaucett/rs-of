#![cfg(all(
    target_os = "linux",
    feature = "sql",
    feature = "redb",
    feature = "native-stage"
))]

use core::{
    future::ready,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use std::{
    env, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Instant,
};

use ofdb_sql::{
    Database, QueryParams, Value,
    history::{MAX_MESSAGE_BYTES, SessionConfig, SyncKey, SyncRole, SyncSelection, SyncTransport},
};
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::timeout,
};
use uuid::Uuid;

const ROWS: usize = 500;
const UPDATES: usize = 1500;
const DELETES: usize = 100;
const BODY_LEN: usize = 512;

const WORKLOADS: &[&str] = &[
    "cold-pull-restore",
    "initial-exchange",
    "unchanged-broad",
    "unchanged-selected",
    "single-edit-selected",
    "single-edit-broad",
    "offline-edits",
    "near-frame-bound",
    "beyond-frame-bound",
    "beyond-session-bound",
];

#[allow(
    clippy::struct_field_names,
    reason = "metric fields are explicitly denominated in bytes"
)]
#[derive(Default)]
struct Metrics {
    sent_bytes: AtomicU64,
    received_bytes: AtomicU64,
    max_frame_bytes: AtomicU64,
    manifest_frame_bytes: AtomicU64,
    stage_peak_bytes: AtomicU64,
}

impl Metrics {
    fn sample_stage(&self, replica_dir: &Path) {
        let bytes = open_tmpfile_bytes(replica_dir);
        self.stage_peak_bytes.fetch_max(bytes, Ordering::Relaxed);
    }

    fn wire_bytes(&self) -> u64 {
        self.sent_bytes
            .load(Ordering::Relaxed)
            .saturating_add(self.received_bytes.load(Ordering::Relaxed))
    }
}

struct MeasuredTransport {
    tx: UnboundedSender<Vec<u8>>,
    rx: UnboundedReceiver<Vec<u8>>,
    replica_dir: PathBuf,
    metrics: Arc<Metrics>,
}

impl MeasuredTransport {
    fn pair(left_dir: &Path, right_dir: &Path) -> (Self, Arc<Metrics>, Self, Arc<Metrics>) {
        let (tx_lr, rx_lr) = unbounded_channel();
        let (tx_rl, rx_rl) = unbounded_channel();
        let left_metrics = Arc::new(Metrics::default());
        let right_metrics = Arc::new(Metrics::default());
        (
            Self {
                tx: tx_lr,
                rx: rx_rl,
                replica_dir: left_dir.canonicalize().expect("canonical left dir"),
                metrics: Arc::clone(&left_metrics),
            },
            left_metrics,
            Self {
                tx: tx_rl,
                rx: rx_lr,
                replica_dir: right_dir.canonicalize().expect("canonical right dir"),
                metrics: Arc::clone(&right_metrics),
            },
            right_metrics,
        )
    }
}

impl SyncTransport for MeasuredTransport {
    type Error = io::Error;

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        self.metrics.sample_stage(&self.replica_dir);
        let frame = self
            .rx
            .recv()
            .await
            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        self.metrics.sample_stage(&self.replica_dir);
        if frame.len() > MAX_MESSAGE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame exceeds MAX_MESSAGE_BYTES",
            ));
        }
        self.metrics
            .received_bytes
            .fetch_add(frame.len() as u64, Ordering::Relaxed);
        self.metrics
            .max_frame_bytes
            .fetch_max(frame.len() as u64, Ordering::Relaxed);
        Ok(frame)
    }

    fn send(&mut self, frame: Vec<u8>) -> impl Future<Output = io::Result<()>> {
        if frame.len() > MAX_MESSAGE_BYTES {
            return ready(Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame exceeds MAX_MESSAGE_BYTES",
            )));
        }
        if frame.first() == Some(&2) {
            let _ = self.metrics.manifest_frame_bytes.compare_exchange(
                0,
                frame.len() as u64,
                Ordering::Relaxed,
                Ordering::Relaxed,
            );
        }
        self.metrics
            .sent_bytes
            .fetch_add(frame.len() as u64, Ordering::Relaxed);
        self.metrics
            .max_frame_bytes
            .fetch_max(frame.len() as u64, Ordering::Relaxed);
        ready(
            self.tx
                .send(frame)
                .map_err(|_error| io::Error::from(io::ErrorKind::BrokenPipe)),
        )
    }
}

fn open_tmpfile_bytes(canonical_dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir("/proc/self/fd") else {
        return 0;
    };
    let mut total_bytes = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(target) = fs::read_link(&path) else {
            continue;
        };
        if !target.starts_with(canonical_dir) {
            continue;
        }
        if let Ok(meta) = fs::metadata(&path)
            && meta.nlink() == 0
        {
            total_bytes = total_bytes.saturating_add(meta.len());
        }
    }
    total_bytes
}

fn read_proc_memory_kib() -> (u64, u64) {
    let status = fs::read_to_string("/proc/self/status").expect("read /proc/self/status");
    let mut rss = 0u64;
    let mut hwm = 0u64;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss = rest
                .split_whitespace()
                .next()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("VmHWM:") {
            hwm = rest
                .split_whitespace()
                .next()
                .and_then(|value| value.parse().ok())
                .unwrap_or(0);
        }
    }
    (rss, hwm)
}

fn body_pattern(tag: &str, len: usize) -> String {
    const ALPHABET: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut state = 0xcbf2_9ce4_8422_2325_u64;
    for byte in tag.bytes() {
        state ^= u64::from(byte);
        state = state.wrapping_mul(0x0100_0000_01b3);
    }
    if state == 0 {
        state = 0x9e37_79b9_7f4a_7c15;
    }
    let mut out = String::with_capacity(len);
    out.push_str(tag);
    out.push(':');
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let idx = usize::from(u8::try_from(state % (ALPHABET.len() as u64)).expect("fits u8"));
        out.push(char::from(ALPHABET[idx]));
    }
    out.truncate(len);
    out
}

fn uuid_param(id: Uuid) -> QueryParams {
    QueryParams::Positional(vec![Value::Uuid(id)])
}

async fn history_bytes(database: &Database) -> u64 {
    database
        .export_history()
        .await
        .expect("export history")
        .iter()
        .fold(0u64, |acc, unit| {
            let SyncKey::Row { table, row } = &unit.key;
            acc.saturating_add(
                (unit.state.len() + unit.metadata.len() + table.len() + row.as_bytes().len() + 64)
                    as u64,
            )
        })
}

async fn seed_fixture(source_path: &Path, peer_path: &Path) -> (Uuid, Uuid, Uuid) {
    let source = Database::open(source_path).expect("open source");
    let client = source.client();
    client
        .execute_sql(
            "CREATE TABLE entries (id UUID PRIMARY KEY, slug TEXT NOT NULL, body TEXT NOT NULL, revision INTEGER NOT NULL); \
             CREATE INDEX idx_entries_slug ON entries (slug)",
            None,
        )
        .await
        .expect("create schema");
    let mut ids = Vec::with_capacity(ROWS);
    for index in 0..ROWS {
        let slug = format!("slug-{index:04}");
        let body = body_pattern(&format!("row-{index:04}"), BODY_LEN);
        let res = client
            .execute_sql(
                &format!(
                    "INSERT INTO entries (slug, body, revision) VALUES ('{slug}', '{body}', 0) RETURNING id"
                ),
                None,
            )
            .await
            .expect("insert row");
        let Value::Uuid(id) = res[0].rows[0].values[0] else {
            panic!("expected UUID id");
        };
        ids.push(id);
    }
    for step in 0..UPDATES {
        let index = step % ROWS;
        let id = ids[index];
        let revision = step / ROWS + 1;
        let body = body_pattern(&format!("upd-{index:04}-r{revision}"), BODY_LEN);
        client
            .execute_sql(
                &format!("UPDATE entries SET body = '{body}', revision = {revision} WHERE id = $1"),
                Some(&uuid_param(id)),
            )
            .await
            .expect("update row");
    }
    for &id in ids.iter().take(DELETES) {
        client
            .execute_sql("DELETE FROM entries WHERE id = $1", Some(&uuid_param(id)))
            .await
            .expect("delete row");
    }

    let peer_dir = tempfile::tempdir().expect("temp peer dir");
    let source_dir = source_path.parent().expect("source parent");
    let peer = Database::open(peer_path).expect("open peer");
    let (mut src_tx, _, mut peer_tx, _) = MeasuredTransport::pair(source_dir, peer_dir.path());
    let default_cfg = SessionConfig::default();
    let (s_res, p_res) = timeout(Duration::from_secs(60), async {
        tokio::join!(
            source.history_session().exchange_selected(
                &mut src_tx,
                &default_cfg,
                SyncRole::Initiator,
                SyncSelection::All,
                || ready(Ok(())),
            ),
            peer.history_session().exchange_selected(
                &mut peer_tx,
                &default_cfg,
                SyncRole::Responder,
                SyncSelection::All,
                || ready(Ok(())),
            ),
        )
    })
    .await
    .expect("seed peer exchange");
    s_res.expect("seed source");
    p_res.expect("seed peer");
    (ids[150], ids[200], ids[250])
}

async fn measure_manifest_overhead(fixture_root: &Path) {
    let base_dir = fixture_root.join("manifest-base");
    let empty_dir = fixture_root.join("manifest-empty");
    fs::create_dir_all(&base_dir).expect("base dir");
    fs::create_dir_all(&empty_dir).expect("empty dir");
    let base = Database::open(base_dir.join("base.redb")).expect("open base");
    base.client()
        .execute_sql(
            "CREATE TABLE entries (id UUID PRIMARY KEY, slug TEXT NOT NULL, body TEXT NOT NULL, revision INTEGER NOT NULL); \
             CREATE INDEX idx_entries_slug ON entries (slug)",
            None,
        )
        .await
        .expect("create baseline schema");
    let empty = Database::open(empty_dir.join("empty.redb")).expect("open empty");
    let (mut b_tx, b_m, mut e_tx, _) = MeasuredTransport::pair(&base_dir, &empty_dir);
    let default_cfg = SessionConfig::default();
    let (b_res, e_res) = tokio::join!(
        base.history_session().exchange_selected(
            &mut b_tx,
            &default_cfg,
            SyncRole::Initiator,
            SyncSelection::All,
            || ready(Ok(())),
        ),
        empty.history_session().exchange_selected(
            &mut e_tx,
            &default_cfg,
            SyncRole::Responder,
            SyncSelection::All,
            || ready(Ok(())),
        ),
    );
    b_res.expect("baseline exchange");
    e_res.expect("empty exchange");
    let baseline_entries = base.export_history().await.expect("base history").len();
    let baseline_manifest_bytes = b_m
        .manifest_frame_bytes
        .load(Ordering::Relaxed)
        .saturating_sub(1);

    let full_src_dir = fixture_root.join("source");
    let full_dst_dir = fixture_root.join("manifest-dst");
    fs::create_dir_all(&full_dst_dir).expect("full dst dir");
    let full_src = Database::open_existing(full_src_dir.join("source.redb")).expect("open full");
    let full_dst = Database::open(full_dst_dir.join("dst.redb")).expect("open full dst");
    let (mut s_tx, s_m, mut d_tx, _) = MeasuredTransport::pair(&full_src_dir, &full_dst_dir);
    let (s_res, d_res) = tokio::join!(
        full_src.history_session().exchange_selected(
            &mut s_tx,
            &default_cfg,
            SyncRole::Initiator,
            SyncSelection::All,
            || ready(Ok(())),
        ),
        full_dst.history_session().exchange_selected(
            &mut d_tx,
            &default_cfg,
            SyncRole::Responder,
            SyncSelection::All,
            || ready(Ok(())),
        ),
    );
    s_res.expect("full manifest exchange");
    d_res.expect("full manifest dst");
    let full_entries = full_src.export_history().await.expect("full history").len();
    let full_manifest_bytes = s_m
        .manifest_frame_bytes
        .load(Ordering::Relaxed)
        .saturating_sub(1);
    let row_entries = full_entries.saturating_sub(baseline_entries);
    let row_bytes_total = full_manifest_bytes.saturating_sub(baseline_manifest_bytes);
    let bytes_per_row = row_bytes_total / row_entries.max(1) as u64;
    // Account for 1-byte SyncMessage::Manifest tag and 3-byte Postcard Vec length varint (>16,383).
    let ceiling_rows =
        (MAX_MESSAGE_BYTES as u64 - 1 - 3 - baseline_manifest_bytes) / bytes_per_row.max(1);
    println!(
        "manifest_summary baseline_entries={baseline_entries} baseline_manifest_bytes={baseline_manifest_bytes} \
         full_entries={full_entries} full_manifest_bytes={full_manifest_bytes} \
         entries_row_count={row_entries} bytes_per_row={bytes_per_row} \
         max_1mib_manifest_rows={ceiling_rows}"
    );
}

#[allow(
    clippy::too_many_lines,
    clippy::too_many_arguments,
    reason = "single child dispatcher runs one isolated SQL workload per process"
)]
async fn run_child(
    workload: &str,
    fixture_root: &Path,
    edited_id: Uuid,
    deleted_id: Uuid,
    peer_updated_id: Uuid,
) {
    let work = tempfile::tempdir().expect("workload tempdir");
    let left_dir = work.path().join("left");
    let right_dir = work.path().join("right");
    fs::create_dir_all(&left_dir).expect("left dir");
    fs::create_dir_all(&right_dir).expect("right dir");
    let left_path = left_dir.join("left.redb");
    let right_path = right_dir.join("right.redb");
    let src_fixture = fixture_root.join("source/source.redb");
    let peer_fixture = fixture_root.join("peer/peer.redb");

    let (rss_before, _) = read_proc_memory_kib();
    let start = Instant::now();
    let (
        retained_redb_bytes,
        retained_history_bytes,
        wire_bytes,
        max_frame_bytes,
        stage_peak_bytes,
        outcome,
    ) = match workload {
        "cold-pull-restore" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            let source = Database::open_existing(&left_path).expect("open source");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_hist = history_bytes(&source).await;
            let restored = Database::open(&right_path).expect("open empty restored");
            let (mut l_tx, l_m, mut r_tx, r_m) = MeasuredTransport::pair(&left_dir, &right_dir);
            let r_canon = right_dir.canonicalize().expect("canon right");
            let r_m_check = Arc::clone(&r_m);
            let default_cfg = SessionConfig::default();
            let (l_res, r_res) = tokio::join!(
                source.history_session().serve_pull(&mut l_tx, &default_cfg),
                restored.history_session().exchange(
                    &mut r_tx,
                    &default_cfg,
                    SyncRole::Initiator,
                    || {
                        r_m_check.sample_stage(&r_canon);
                        ready(Ok(()))
                    },
                ),
            );
            let outcome = match (l_res, r_res) {
                (Ok(_), Ok(_)) => "ok".to_owned(),
                (Err(err), _) | (_, Err(err)) => format!("err:{err}"),
            };
            let peak = l_m
                .stage_peak_bytes
                .load(Ordering::Relaxed)
                .max(r_m.stage_peak_bytes.load(Ordering::Relaxed));
            (
                retained_redb,
                retained_hist,
                l_m.wire_bytes(),
                l_m.max_frame_bytes.load(Ordering::Relaxed),
                peak,
                outcome,
            )
        }
        "initial-exchange" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            let source = Database::open_existing(&left_path).expect("open source");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_hist = history_bytes(&source).await;
            let peer = Database::open(&right_path).expect("open empty peer");
            run_pair(
                &source,
                &left_dir,
                SyncSelection::All,
                &peer,
                &right_dir,
                SyncSelection::All,
                &SessionConfig::default(),
                &SessionConfig::default(),
                retained_redb,
                retained_hist,
            )
            .await
        }
        "unchanged-broad" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            fs::copy(&peer_fixture, &right_path).expect("copy peer");
            let source = Database::open_existing(&left_path).expect("open source");
            let peer = Database::open_existing(&right_path).expect("open peer");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_hist = history_bytes(&source).await;
            run_pair(
                &source,
                &left_dir,
                SyncSelection::All,
                &peer,
                &right_dir,
                SyncSelection::All,
                &SessionConfig::default(),
                &SessionConfig::default(),
                retained_redb,
                retained_hist,
            )
            .await
        }
        "unchanged-selected" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            fs::copy(&peer_fixture, &right_path).expect("copy peer");
            let source = Database::open_existing(&left_path).expect("open source");
            let peer = Database::open_existing(&right_path).expect("open peer");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_hist = history_bytes(&source).await;
            let empty = SyncSelection::Selected {
                tables: Vec::new(),
                rows: Vec::new(),
            };
            run_pair(
                &source,
                &left_dir,
                empty.clone(),
                &peer,
                &right_dir,
                empty,
                &SessionConfig::default(),
                &SessionConfig::default(),
                retained_redb,
                retained_hist,
            )
            .await
        }
        "single-edit-selected" | "single-edit-broad" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            fs::copy(&peer_fixture, &right_path).expect("copy peer");
            let source = Database::open_existing(&left_path).expect("open source");
            let peer = Database::open_existing(&right_path).expect("open peer");
            let body = body_pattern("single-edit", BODY_LEN);
            source
                .client()
                .execute_sql(
                    &format!("UPDATE entries SET body = '{body}', revision = 99 WHERE id = $1"),
                    Some(&uuid_param(edited_id)),
                )
                .await
                .expect("single edit");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_hist = history_bytes(&source).await;
            let (l_sel, r_sel) = if workload == "single-edit-selected" {
                (
                    SyncSelection::Selected {
                        tables: Vec::new(),
                        rows: vec![SyncKey::Row {
                            table: "entries".into(),
                            row: edited_id,
                        }],
                    },
                    SyncSelection::Selected {
                        tables: Vec::new(),
                        rows: Vec::new(),
                    },
                )
            } else {
                (SyncSelection::All, SyncSelection::All)
            };
            run_pair(
                &source,
                &left_dir,
                l_sel,
                &peer,
                &right_dir,
                r_sel,
                &SessionConfig::default(),
                &SessionConfig::default(),
                retained_redb,
                retained_hist,
            )
            .await
        }
        "offline-edits" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            fs::copy(&peer_fixture, &right_path).expect("copy peer");
            let source = Database::open_existing(&left_path).expect("open source");
            let peer = Database::open_existing(&right_path).expect("open peer");
            source
                .client()
                .execute_sql(
                    &format!(
                        "INSERT INTO entries (slug, body, revision) VALUES ('off-l', '{}', 1)",
                        body_pattern("off-l", BODY_LEN),
                    ),
                    None,
                )
                .await
                .expect("left offline insert");
            source
                .client()
                .execute_sql(
                    &format!(
                        "UPDATE entries SET body = '{}', revision = 100 WHERE id = $1",
                        body_pattern("off-lu", BODY_LEN),
                    ),
                    Some(&uuid_param(edited_id)),
                )
                .await
                .expect("left offline update");
            source
                .client()
                .execute_sql(
                    "DELETE FROM entries WHERE id = $1",
                    Some(&uuid_param(deleted_id)),
                )
                .await
                .expect("left offline delete");
            peer.client()
                .execute_sql(
                    &format!(
                        "INSERT INTO entries (slug, body, revision) VALUES ('off-r', '{}', 1)",
                        body_pattern("off-r", BODY_LEN),
                    ),
                    None,
                )
                .await
                .expect("right offline insert");
            peer.client()
                .execute_sql(
                    &format!(
                        "UPDATE entries SET body = '{}', revision = 101 WHERE id = $1",
                        body_pattern("off-ru", BODY_LEN),
                    ),
                    Some(&uuid_param(peer_updated_id)),
                )
                .await
                .expect("right offline update");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_hist = history_bytes(&source).await;
            run_pair(
                &source,
                &left_dir,
                SyncSelection::All,
                &peer,
                &right_dir,
                SyncSelection::All,
                &SessionConfig::default(),
                &SessionConfig::default(),
                retained_redb,
                retained_hist,
            )
            .await
        }
        "near-frame-bound" | "beyond-frame-bound" => {
            let len = if workload == "near-frame-bound" {
                1_100 * 1024
            } else {
                1_600 * 1024
            };
            let source = Database::open(&left_path).expect("open source");
            source
                .client()
                .execute_sql(
                    &format!(
                        "CREATE TABLE blobs (id UUID PRIMARY KEY, body TEXT NOT NULL); \
                             INSERT INTO blobs (body) VALUES ('{}')",
                        body_pattern("frame", len)
                    ),
                    None,
                )
                .await
                .expect("seed blob row");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_hist = history_bytes(&source).await;
            let peer = Database::open(&right_path).expect("open empty peer");
            run_pair(
                &source,
                &left_dir,
                SyncSelection::All,
                &peer,
                &right_dir,
                SyncSelection::All,
                &SessionConfig::default(),
                &SessionConfig::default(),
                retained_redb,
                retained_hist,
            )
            .await
        }
        "beyond-session-bound" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            let source = Database::open_existing(&left_path).expect("open source");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_hist = history_bytes(&source).await;
            let peer = Database::open(&right_path).expect("open empty peer");
            let tight = SessionConfig {
                max_session_bytes: usize::try_from(retained_hist).expect("fits usize"),
                ..SessionConfig::default()
            };
            run_pair(
                &source,
                &left_dir,
                SyncSelection::All,
                &peer,
                &right_dir,
                SyncSelection::All,
                &SessionConfig::default(),
                &tight,
                retained_redb,
                retained_hist,
            )
            .await
        }
        other => panic!("unknown workload {other}"),
    };
    let elapsed_ms = start.elapsed().as_millis();
    let (rss_after, peak_rss_kib) = read_proc_memory_kib();
    println!(
        "workload={workload} rss_before_kib={rss_before} rss_after_kib={rss_after} \
         peak_rss_kib={peak_rss_kib} retained_redb_bytes={retained_redb_bytes} \
         retained_history_bytes={retained_history_bytes} wire_bytes={wire_bytes} \
         max_frame_bytes={max_frame_bytes} stage_peak_bytes={stage_peak_bytes} \
         elapsed_ms={elapsed_ms} outcome=\"{outcome}\""
    );
}

#[allow(
    clippy::too_many_arguments,
    reason = "helper runs one symmetric exchange pair and returns collected metrics"
)]
async fn run_pair(
    left: &Database,
    left_dir: &Path,
    left_sel: SyncSelection,
    right: &Database,
    right_dir: &Path,
    right_sel: SyncSelection,
    left_cfg: &SessionConfig,
    right_cfg: &SessionConfig,
    retained_redb_bytes: u64,
    retained_history_bytes: u64,
) -> (u64, u64, u64, u64, u64, String) {
    let (mut l_tx, l_m, mut r_tx, r_m) = MeasuredTransport::pair(left_dir, right_dir);
    let l_canon = left_dir.canonicalize().expect("canon left");
    let r_canon = right_dir.canonicalize().expect("canon right");
    let l_m_check = Arc::clone(&l_m);
    let r_m_check = Arc::clone(&r_m);
    let (l_res, r_res) = timeout(Duration::from_secs(60), async {
        tokio::join!(
            left.history_session().exchange_selected(
                &mut l_tx,
                left_cfg,
                SyncRole::Initiator,
                left_sel,
                || {
                    l_m_check.sample_stage(&l_canon);
                    ready(Ok(()))
                },
            ),
            right.history_session().exchange_selected(
                &mut r_tx,
                right_cfg,
                SyncRole::Responder,
                right_sel,
                || {
                    r_m_check.sample_stage(&r_canon);
                    ready(Ok(()))
                },
            ),
        )
    })
    .await
    .expect("pair finishes");
    let outcome = match (l_res, r_res) {
        (Ok(_), Ok(_)) => "ok".to_owned(),
        (Ok(_), Err(err)) | (Err(err), Ok(_)) => format!("err:{err}"),
        (Err(l_err), Err(r_err)) => format!("err:left={l_err};right={r_err}"),
    };
    let peak = l_m
        .stage_peak_bytes
        .load(Ordering::Relaxed)
        .max(r_m.stage_peak_bytes.load(Ordering::Relaxed));
    (
        retained_redb_bytes,
        retained_history_bytes,
        l_m.wire_bytes(),
        l_m.max_frame_bytes.load(Ordering::Relaxed),
        peak,
        outcome,
    )
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() == 6 && args[1] == "--child" {
        let workload = &args[2];
        let fixture_root = PathBuf::from(&args[3]);
        let ids: Vec<Uuid> = args[4]
            .split(',')
            .map(|part| part.parse().expect("uuid arg"))
            .collect();
        assert_eq!(ids.len(), 3);
        let _ = &args[5];
        run_child(workload, &fixture_root, ids[0], ids[1], ids[2]).await;
        return;
    }

    let fixture = tempfile::tempdir().expect("fixture tempdir");
    let source_dir = fixture.path().join("source");
    let peer_dir = fixture.path().join("peer");
    fs::create_dir_all(&source_dir).expect("source dir");
    fs::create_dir_all(&peer_dir).expect("peer dir");
    let source_path = source_dir.join("source.redb");
    let peer_path = peer_dir.join("peer.redb");
    let (edited_id, deleted_id, peer_updated_id) = seed_fixture(&source_path, &peer_path).await;
    println!(
        "fixture=sql rows={ROWS} updates={UPDATES} deletes={DELETES} body_bytes={BODY_LEN} \
         max_message_bytes={MAX_MESSAGE_BYTES} default_max_session_bytes={}",
        SessionConfig::default().max_session_bytes
    );
    measure_manifest_overhead(fixture.path()).await;

    let exe = env::current_exe().expect("current exe");
    let id_arg = format!("{edited_id},{deleted_id},{peer_updated_id}");
    for workload in WORKLOADS {
        let status = Command::new(&exe)
            .args([
                "--child",
                workload,
                fixture.path().to_str().expect("utf8 fixture path"),
                &id_arg,
                "end",
            ])
            .status()
            .expect("spawn workload child");
        assert!(status.success(), "child workload {workload} failed");
    }
}
