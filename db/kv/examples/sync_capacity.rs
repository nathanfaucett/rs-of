#[cfg(target_os = "linux")]
#[path = "../tests/sync_capacity_support/mod.rs"]
mod support;

#[cfg(target_os = "linux")]
mod linux_main {
    use core::{future::ready, time::Duration};
    use std::{collections::BTreeMap, env, fs, path::Path, process::Command, time::Instant};

    use ofdb_kv::{Database, JsonNumber, JsonValue, KvInvalidation, SyncConfig, SyncRole, Value};
    use tokio::{runtime::Builder, time::timeout};

    use super::support::{
        MeasuredTransport, ascii_payload, read_proc_memory_kib, storage_kv_config,
    };

    const KEYS: usize = 500;
    const UPDATES: usize = 1500;
    const DELETES: usize = 100;
    const RECREATES: usize = 25;
    const VALUE_LEN: usize = 512;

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
            let value = if index.is_multiple_of(2) {
                json_value(&format!("init-{index:04}"), 0, VALUE_LEN - 48)
            } else {
                Value::Text(ascii_payload(&format!("init-{index:04}"), VALUE_LEN))
            };
            client.set(&key, value, None).await.expect("seed key");
        }
        for step in 0..UPDATES {
            let index = step % KEYS;
            let rev = i64::try_from(step / KEYS + 1).expect("rev fits i64");
            let key = format!("key-{index:04}");
            let value = if index.is_multiple_of(2) {
                json_value(&format!("upd-{index:04}-r{rev}"), rev, VALUE_LEN - 48)
            } else {
                Value::Text(ascii_payload(&format!("upd-{index:04}-r{rev}"), VALUE_LEN))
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
                    Value::Text(ascii_payload(&format!("recreated-{index:04}"), VALUE_LEN)),
                    None,
                )
                .await
                .expect("recreate key");
        }

        let source_dir = source_path.parent().expect("source parent");
        let peer_dir = peer_path.parent().expect("peer parent");
        let peer = Database::open(peer_path).expect("open peer kv");
        let storage_cfg = storage_kv_config();
        let (mut l_tx, _, mut r_tx, _) =
            MeasuredTransport::pair(source_dir, peer_dir, storage_cfg.max_frame_bytes, false);
        let (l_res, r_res) = timeout(Duration::from_secs(60), async {
            tokio::join!(
                Box::pin(source.exchange_history_selected(
                    &mut l_tx,
                    SyncRole::Initiator,
                    storage_cfg,
                    &[KvInvalidation::All],
                    || ready(Ok(())),
                )),
                Box::pin(peer.exchange_history_selected(
                    &mut r_tx,
                    SyncRole::Responder,
                    storage_cfg,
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
        clippy::struct_field_names,
        reason = "metric fields are explicitly denominated in bytes"
    )]
    struct WorkloadMetrics {
        retained_redb_bytes: u64,
        retained_snapshot_bytes: u64,
        wire_bytes: u64,
        left_sent_bytes: u64,
        left_received_bytes: u64,
        right_sent_bytes: u64,
        right_received_bytes: u64,
        max_frame_bytes: u64,
        stage_peak_bytes: u64,
        outcome: String,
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
    ) -> WorkloadMetrics {
        let max_frame = left_cfg.max_frame_bytes.max(right_cfg.max_frame_bytes);
        let (l_tx, l_m, r_tx, r_m) = MeasuredTransport::pair(left_dir, right_dir, max_frame, false);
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
        WorkloadMetrics {
            retained_redb_bytes,
            retained_snapshot_bytes,
            wire_bytes: l_m.wire_bytes(),
            left_sent_bytes: l_m.sent_bytes(),
            left_received_bytes: l_m.received_bytes(),
            right_sent_bytes: r_m.sent_bytes(),
            right_received_bytes: r_m.received_bytes(),
            max_frame_bytes: l_m.max_frame_bytes(),
            stage_peak_bytes: l_m.stage_peak().max(r_m.stage_peak()),
            outcome,
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "single child dispatcher runs one isolated KV workload per process"
    )]
    async fn run_child(workload: &str, fixture_root: &Path) {
        let storage_cfg = storage_kv_config();
        let work = tempfile::tempdir().expect("workload tempdir");
        let left_dir = work.path().join("left");
        let right_dir = work.path().join("right");
        fs::create_dir_all(&left_dir).expect("left dir");
        fs::create_dir_all(&right_dir).expect("right dir");
        let left_path = left_dir.join("left.kv.redb");
        let right_path = right_dir.join("right.kv.redb");
        let src_fixture = fixture_root.join("source/source.kv.redb");
        let peer_fixture = fixture_root.join("peer/peer.kv.redb");

        let (rss_before, _) = read_proc_memory_kib().expect("read /proc/self/status");
        let start = Instant::now();
        let metrics = match workload {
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
                    storage_cfg,
                    &peer,
                    &right_dir,
                    &[KvInvalidation::All],
                    storage_cfg,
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
                    storage_cfg,
                    &peer,
                    &right_dir,
                    &[KvInvalidation::All],
                    storage_cfg,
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
                    storage_cfg,
                    &peer,
                    &right_dir,
                    &[],
                    storage_cfg,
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
                    storage_cfg,
                    &peer,
                    &right_dir,
                    &r_inv,
                    storage_cfg,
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
                    storage_cfg,
                    &peer,
                    &right_dir,
                    &[KvInvalidation::All],
                    storage_cfg,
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
                    .set("blob", Value::Text(ascii_payload("frame", len)), None)
                    .await
                    .expect("seed blob");
                let retained_redb = fs::metadata(&left_path).expect("meta").len();
                let retained_snap = snapshot_bytes(&source).await;
                let peer = Database::open(&right_path).expect("open empty peer");
                run_pair(
                    &source,
                    &left_dir,
                    &[KvInvalidation::All],
                    storage_cfg,
                    &peer,
                    &right_dir,
                    &[KvInvalidation::All],
                    storage_cfg,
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
                    ..storage_cfg
                };
                run_pair(
                    &source,
                    &left_dir,
                    &[KvInvalidation::All],
                    storage_cfg,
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
        let (rss_after, peak_rss_kib) = read_proc_memory_kib().expect("read /proc/self/status");
        println!(
            "workload={workload} rss_before_kib={rss_before} rss_after_kib={rss_after} \
         peak_rss_kib={peak_rss_kib} retained_redb_bytes={} \
         retained_snapshot_bytes={} wire_bytes={} \
         left_sent_bytes={} left_received_bytes={} \
         right_sent_bytes={} right_received_bytes={} \
         max_frame_bytes={} stage_peak_bytes={} \
         elapsed_ms={elapsed_ms} outcome=\"{}\"",
            metrics.retained_redb_bytes,
            metrics.retained_snapshot_bytes,
            metrics.wire_bytes,
            metrics.left_sent_bytes,
            metrics.left_received_bytes,
            metrics.right_sent_bytes,
            metrics.right_received_bytes,
            metrics.max_frame_bytes,
            metrics.stage_peak_bytes,
            metrics.outcome,
        );
    }

    async fn run() {
        let args: Vec<String> = env::args().collect();
        if args.len() == 4 && args[1] == "--child" {
            run_child(&args[2], Path::new(&args[3])).await;
            return;
        }

        let storage_cfg = storage_kv_config();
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
            storage_cfg.max_frame_bytes,
            storage_cfg.max_session_bytes,
            storage_cfg.max_inventory_bytes,
            storage_cfg.max_inventory_entries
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

    pub fn main() {
        Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("build tokio runtime")
            .block_on(run());
    }
}

#[cfg(target_os = "linux")]
fn main() {
    linux_main::main();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("sync_capacity requires Linux (/proc and O_TMPFILE)");
}
