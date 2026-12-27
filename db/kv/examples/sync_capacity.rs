#![cfg(all(target_os = "linux", feature = "redb", feature = "sync"))]

use core::{
    future::ready,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use std::{
    collections::BTreeMap,
    env, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Instant,
};

use ofdb_kv::{
    Database, JsonNumber, JsonValue, KvInvalidation, SyncConfig, SyncRole, SyncTransport, Value,
};
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::timeout,
};

const KEYS: usize = 500;
const UPDATES: usize = 1500;
const DELETES: usize = 100;
const RECREATES: usize = 25;
const VALUE_LEN: usize = 512;

const STORAGE_KV_CONFIG: SyncConfig = SyncConfig {
    max_frame_bytes: 1024 * 1024,
    max_snapshots_per_batch: 128,
    max_session_bytes: 256 * 1024 * 1024,
    max_inventory_bytes: 64 * 1024 * 1024,
    max_inventory_entries: 65_536,
};

const WORKLOADS: &[&str] = &[
    "initial-exchange",
    "unchanged-broad",
    "unchanged-selected",
    "single-edit-selected",
    "single-edit-broad",
    "offline-edits",
    "near-storage-frame-bound",
    "beyond-storage-frame-bound",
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
    stage_peak_bytes: AtomicU64,
}

impl Metrics {
    fn sample_stage(&self, replica_dir: &Path) {
        self.stage_peak_bytes
            .fetch_max(open_tmpfile_bytes(replica_dir), Ordering::Relaxed);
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
    max_frame_bytes: usize,
    metrics: Arc<Metrics>,
}

impl MeasuredTransport {
    fn pair(
        left_dir: &Path,
        right_dir: &Path,
        max_frame_bytes: usize,
    ) -> (Self, Arc<Metrics>, Self, Arc<Metrics>) {
        let (tx_lr, rx_lr) = unbounded_channel();
        let (tx_rl, rx_rl) = unbounded_channel();
        let left_metrics = Arc::new(Metrics::default());
        let right_metrics = Arc::new(Metrics::default());
        (
            Self {
                tx: tx_lr,
                rx: rx_rl,
                replica_dir: left_dir.canonicalize().expect("canonical left dir"),
                max_frame_bytes,
                metrics: Arc::clone(&left_metrics),
            },
            left_metrics,
            Self {
                tx: tx_rl,
                rx: rx_lr,
                replica_dir: right_dir.canonicalize().expect("canonical right dir"),
                max_frame_bytes,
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
        if frame.len() > self.max_frame_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame exceeds max_frame_bytes",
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
        if frame.len() > self.max_frame_bytes {
            return ready(Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame exceeds max_frame_bytes",
            )));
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

fn text_pattern(tag: &str, len: usize) -> String {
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

fn json_value(tag: &str, rev: i64, payload_len: usize) -> Value {
    let mut map = BTreeMap::new();
    map.insert("tag".to_owned(), JsonValue::String(tag.to_owned()));
    map.insert("rev".to_owned(), JsonValue::Number(JsonNumber::from(rev)));
    map.insert(
        "body".to_owned(),
        JsonValue::String(text_pattern(tag, payload_len)),
    );
    Value::Json(JsonValue::Object(map))
}

async fn snapshot_bytes(database: &Database) -> u64 {
    database
        .export_snapshots()
        .await
        .expect("export snapshots")
        .iter()
        .fold(0u64, |acc, snap| {
            acc.saturating_add((snap.key.id.len() + snap.payload.len()) as u64)
        })
}

async fn seed_fixture(source_path: &Path, peer_path: &Path) {
    let source = Database::open(source_path).expect("open source kv");
    let client = source.client();
    for index in 0..KEYS {
        let key = format!("key-{index:04}");
        let value = if index % 2 == 0 {
            json_value(&format!("init-{index:04}"), 0, VALUE_LEN - 48)
        } else {
            Value::Text(text_pattern(&format!("init-{index:04}"), VALUE_LEN))
        };
        client.set(&key, value, None).await.expect("seed key");
    }
    for step in 0..UPDATES {
        let index = step % KEYS;
        let rev = i64::try_from(step / KEYS + 1).expect("rev fits i64");
        let key = format!("key-{index:04}");
        let value = if index % 2 == 0 {
            json_value(&format!("upd-{index:04}-r{rev}"), rev, VALUE_LEN - 48)
        } else {
            Value::Text(text_pattern(&format!("upd-{index:04}-r{rev}"), VALUE_LEN))
        };
        client.set(&key, value, None).await.expect("update key");
    }
    for index in 0..DELETES {
        client
            .delete(&format!("key-{index:04}"))
            .await
            .expect("delete key");
    }
    for index in 0..RECREATES {
        client
            .set(
                &format!("key-{index:04}"),
                Value::Text(text_pattern(&format!("recreated-{index:04}"), VALUE_LEN)),
                None,
            )
            .await
            .expect("recreate key");
    }

    let source_dir = source_path.parent().expect("source parent");
    let peer_dir = peer_path.parent().expect("peer parent");
    let peer = Database::open(peer_path).expect("open peer kv");
    let (mut l_tx, _, mut r_tx, _) =
        MeasuredTransport::pair(source_dir, peer_dir, STORAGE_KV_CONFIG.max_frame_bytes);
    let (l_res, r_res) = timeout(Duration::from_secs(60), async {
        tokio::join!(
            Box::pin(source.exchange_history_selected(
                &mut l_tx,
                SyncRole::Initiator,
                STORAGE_KV_CONFIG,
                &[KvInvalidation::All],
                || ready(Ok(())),
            )),
            Box::pin(peer.exchange_history_selected(
                &mut r_tx,
                SyncRole::Responder,
                STORAGE_KV_CONFIG,
                &[KvInvalidation::All],
                || ready(Ok(())),
            )),
        )
    })
    .await
    .expect("seed kv peer");
    l_res.expect("seed source kv");
    r_res.expect("seed peer kv");
}

#[allow(
    clippy::too_many_arguments,
    reason = "helper runs one symmetric KV exchange and returns collected metrics"
)]
async fn run_pair(
    left: &Database,
    left_dir: &Path,
    left_inv: &[KvInvalidation],
    left_cfg: SyncConfig,
    right: &Database,
    right_dir: &Path,
    right_inv: &[KvInvalidation],
    right_cfg: SyncConfig,
    retained_redb_bytes: u64,
    retained_snapshot_bytes: u64,
) -> (u64, u64, u64, u64, u64, String) {
    let max_frame = left_cfg.max_frame_bytes.max(right_cfg.max_frame_bytes);
    let (l_tx, l_m, r_tx, r_m) = MeasuredTransport::pair(left_dir, right_dir, max_frame);
    let (l_res, r_res) = timeout(Duration::from_secs(60), async {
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
    .expect("KV pair finishes");
    let outcome = match (l_res, r_res) {
        (Ok(()), Ok(())) => "ok".to_owned(),
        (Ok(()), Err(err)) | (Err(err), Ok(())) => format!("err:{err}"),
        (Err(l_err), Err(r_err)) => format!("err:left={l_err};right={r_err}"),
    };
    let peak = l_m
        .stage_peak_bytes
        .load(Ordering::Relaxed)
        .max(r_m.stage_peak_bytes.load(Ordering::Relaxed));
    (
        retained_redb_bytes,
        retained_snapshot_bytes,
        l_m.wire_bytes(),
        l_m.max_frame_bytes.load(Ordering::Relaxed),
        peak,
        outcome,
    )
}

#[allow(
    clippy::too_many_lines,
    reason = "single child dispatcher runs one isolated KV workload per process"
)]
async fn run_child(workload: &str, fixture_root: &Path) {
    let work = tempfile::tempdir().expect("workload tempdir");
    let left_dir = work.path().join("left");
    let right_dir = work.path().join("right");
    fs::create_dir_all(&left_dir).expect("left dir");
    fs::create_dir_all(&right_dir).expect("right dir");
    let left_path = left_dir.join("left.kv.redb");
    let right_path = right_dir.join("right.kv.redb");
    let src_fixture = fixture_root.join("source/source.kv.redb");
    let peer_fixture = fixture_root.join("peer/peer.kv.redb");

    let (rss_before, _) = read_proc_memory_kib();
    let start = Instant::now();
    let (
        retained_redb_bytes,
        retained_snapshot_bytes,
        wire_bytes,
        max_frame_bytes,
        stage_peak_bytes,
        outcome,
    ) = match workload {
        "initial-exchange" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            let source = Database::open_existing(&left_path).expect("open source");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_snap = snapshot_bytes(&source).await;
            let peer = Database::open(&right_path).expect("open empty peer");
            run_pair(
                &source,
                &left_dir,
                &[KvInvalidation::All],
                STORAGE_KV_CONFIG,
                &peer,
                &right_dir,
                &[KvInvalidation::All],
                STORAGE_KV_CONFIG,
                retained_redb,
                retained_snap,
            )
            .await
        }
        "unchanged-broad" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            fs::copy(&peer_fixture, &right_path).expect("copy peer");
            let source = Database::open_existing(&left_path).expect("open source");
            let peer = Database::open_existing(&right_path).expect("open peer");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_snap = snapshot_bytes(&source).await;
            run_pair(
                &source,
                &left_dir,
                &[KvInvalidation::All],
                STORAGE_KV_CONFIG,
                &peer,
                &right_dir,
                &[KvInvalidation::All],
                STORAGE_KV_CONFIG,
                retained_redb,
                retained_snap,
            )
            .await
        }
        "unchanged-selected" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            fs::copy(&peer_fixture, &right_path).expect("copy peer");
            let source = Database::open_existing(&left_path).expect("open source");
            let peer = Database::open_existing(&right_path).expect("open peer");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_snap = snapshot_bytes(&source).await;
            run_pair(
                &source,
                &left_dir,
                &[],
                STORAGE_KV_CONFIG,
                &peer,
                &right_dir,
                &[],
                STORAGE_KV_CONFIG,
                retained_redb,
                retained_snap,
            )
            .await
        }
        "single-edit-selected" | "single-edit-broad" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            fs::copy(&peer_fixture, &right_path).expect("copy peer");
            let source = Database::open_existing(&left_path).expect("open source");
            let peer = Database::open_existing(&right_path).expect("open peer");
            let mut sub = source.sync_changes().expect("subscribe");
            let init_work = sub.pending();
            sub.acknowledge(&init_work);
            source
                .client()
                .set(
                    "key-0200",
                    json_value("single-edit", 99, VALUE_LEN - 48),
                    None,
                )
                .await
                .expect("single edit");
            let work_token = sub.pending();
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_snap = snapshot_bytes(&source).await;
            let (l_inv, r_inv) = if workload == "single-edit-selected" {
                (source.committed_invalidations(&work_token), Vec::new())
            } else {
                (vec![KvInvalidation::All], vec![KvInvalidation::All])
            };
            let result = run_pair(
                &source,
                &left_dir,
                &l_inv,
                STORAGE_KV_CONFIG,
                &peer,
                &right_dir,
                &r_inv,
                STORAGE_KV_CONFIG,
                retained_redb,
                retained_snap,
            )
            .await;
            sub.acknowledge(&work_token);
            result
        }
        "offline-edits" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            fs::copy(&peer_fixture, &right_path).expect("copy peer");
            let source = Database::open_existing(&left_path).expect("open source");
            let peer = Database::open_existing(&right_path).expect("open peer");
            source
                .client()
                .set("key-0150", json_value("src-map", 100, 256), None)
                .await
                .expect("src map");
            source
                .client()
                .set("offline-src", Value::Text("src".into()), None)
                .await
                .expect("src insert");
            source
                .client()
                .delete("key-0160")
                .await
                .expect("src delete");
            peer.client()
                .set("offline-peer", Value::Text("peer".into()), None)
                .await
                .expect("peer insert");
            peer.client()
                .set("key-0151", Value::Text("peer-scalar".into()), None)
                .await
                .expect("peer scalar");
            peer.client()
                .set("key-0050", Value::Text("peer-recreated".into()), None)
                .await
                .expect("peer recreate");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_snap = snapshot_bytes(&source).await;
            run_pair(
                &source,
                &left_dir,
                &[KvInvalidation::All],
                STORAGE_KV_CONFIG,
                &peer,
                &right_dir,
                &[KvInvalidation::All],
                STORAGE_KV_CONFIG,
                retained_redb,
                retained_snap,
            )
            .await
        }
        "near-storage-frame-bound" | "beyond-storage-frame-bound" => {
            let len = if workload == "near-storage-frame-bound" {
                1_150 * 1024
            } else {
                1_600 * 1024
            };
            let source = Database::open(&left_path).expect("open source");
            source
                .client()
                .set("blob", Value::Text(text_pattern("frame", len)), None)
                .await
                .expect("seed blob");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_snap = snapshot_bytes(&source).await;
            let peer = Database::open(&right_path).expect("open empty peer");
            run_pair(
                &source,
                &left_dir,
                &[KvInvalidation::All],
                STORAGE_KV_CONFIG,
                &peer,
                &right_dir,
                &[KvInvalidation::All],
                STORAGE_KV_CONFIG,
                retained_redb,
                retained_snap,
            )
            .await
        }
        "beyond-session-bound" => {
            fs::copy(&src_fixture, &left_path).expect("copy source");
            let source = Database::open_existing(&left_path).expect("open source");
            let retained_redb = fs::metadata(&left_path).expect("meta").len();
            let retained_snap = snapshot_bytes(&source).await;
            let peer = Database::open(&right_path).expect("open empty peer");
            let tight = SyncConfig {
                max_session_bytes: usize::try_from(retained_snap).expect("fits usize"),
                ..STORAGE_KV_CONFIG
            };
            run_pair(
                &source,
                &left_dir,
                &[KvInvalidation::All],
                STORAGE_KV_CONFIG,
                &peer,
                &right_dir,
                &[KvInvalidation::All],
                tight,
                retained_redb,
                retained_snap,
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
         retained_snapshot_bytes={retained_snapshot_bytes} wire_bytes={wire_bytes} \
         max_frame_bytes={max_frame_bytes} stage_peak_bytes={stage_peak_bytes} \
         elapsed_ms={elapsed_ms} outcome=\"{outcome}\""
    );
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() == 4 && args[1] == "--child" {
        run_child(&args[2], Path::new(&args[3])).await;
        return;
    }

    let fixture = tempfile::tempdir().expect("fixture tempdir");
    let source_dir = fixture.path().join("source");
    let peer_dir = fixture.path().join("peer");
    fs::create_dir_all(&source_dir).expect("source dir");
    fs::create_dir_all(&peer_dir).expect("peer dir");
    seed_fixture(
        &source_dir.join("source.kv.redb"),
        &peer_dir.join("peer.kv.redb"),
    )
    .await;
    println!(
        "fixture=kv keys={KEYS} updates={UPDATES} deletes={DELETES} recreates={RECREATES} \
         value_bytes={VALUE_LEN} max_frame_bytes={} max_session_bytes={} \
         max_inventory_bytes={} max_inventory_entries={}",
        STORAGE_KV_CONFIG.max_frame_bytes,
        STORAGE_KV_CONFIG.max_session_bytes,
        STORAGE_KV_CONFIG.max_inventory_bytes,
        STORAGE_KV_CONFIG.max_inventory_entries
    );

    let exe = env::current_exe().expect("current exe");
    for workload in WORKLOADS {
        let status = Command::new(&exe)
            .args([
                "--child",
                workload,
                fixture.path().to_str().expect("utf8 fixture path"),
            ])
            .status()
            .expect("spawn kv child");
        assert!(status.success(), "child workload {workload} failed");
    }
}
