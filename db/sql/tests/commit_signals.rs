#![cfg(all(
    feature = "redb",
    feature = "sql",
    feature = "in-memory",
    feature = "native-stage"
))]

use core::{future::ready, time::Duration};

use ofdb_sql::{
    Database, QueryParams, SharedHost, Uuid, Value,
    history::{HistoryPublication, SessionConfig, SyncKey, SyncRole, SyncSelection, SyncTransport},
};
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    time::timeout,
};

struct Channel(UnboundedSender<Vec<u8>>, UnboundedReceiver<Vec<u8>>);

impl SyncTransport for Channel {
    type Error = &'static str;

    fn send(&mut self, frame: Vec<u8>) -> impl Future<Output = Result<(), Self::Error>> + Send {
        ready(self.0.send(frame).map_err(|_err| "peer closed"))
    }

    async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
        self.1.recv().await.ok_or("peer closed")
    }
}

fn uuid_param(id: Uuid) -> QueryParams {
    QueryParams::Positional(vec![Value::Uuid(id)])
}

async fn assert_hundred_row_budget(db: &Database, check_watermark: bool) {
    let client = db.client();
    client
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY, code TEXT, g1 TEXT, g2 TEXT); \
             CREATE UNIQUE INDEX idx_code ON items (code); \
             CREATE INDEX idx_g1 ON items (g1); \
             CREATE INDEX idx_g2 ON items (g2)",
            None,
        )
        .await
        .expect("create 3-index table");

    let mut sub = db.sync_changes().expect("sync_changes");
    let mut local_sub = db
        .subscribe_local_commits()
        .expect("subscribe_local_commits");
    let init = sub.pending();
    assert!(sub.acknowledge(&init));
    let init_local = local_sub.pending();
    assert!(local_sub.acknowledge(&init_local));

    let wm_before = db.change_watermark().expect("watermark before");
    let values = (0..100)
        .map(|i| format!("('code-{i:03}', 'a-{}', 'b-{}')", i % 5, i % 7))
        .collect::<Vec<_>>()
        .join(", ");
    client
        .execute_sql(
            &format!("INSERT INTO items (code, g1, g2) VALUES {values}"),
            None,
        )
        .await
        .expect("insert 100 rows");

    let work = sub.pending();
    assert_eq!(work.invalidations().len(), 100);
    for item in work.invalidations() {
        match item {
            btree::StorageInvalidation::Key { table, key } => {
                assert_eq!(table, "items");
                assert_eq!(key.len(), 16);
            }
            other => panic!("expected coalesced row key, got {other:?}"),
        }
    }
    let selection = db
        .committed_invalidations(&work)
        .await
        .expect("committed_invalidations");
    match selection {
        SyncSelection::Selected { tables, rows } => {
            assert_eq!(tables, [] as [String; 0]);
            assert_eq!(rows.len(), 100);
        }
        SyncSelection::All => panic!("100 rows on 3-index table must not escalate to All"),
    }
    assert!(sub.acknowledge(&work));
    assert_eq!(local_sub.pending().invalidations().len(), 100);
    if check_watermark {
        let wm_after = db.change_watermark().expect("watermark after");
        assert_ne!(wm_before, wm_after);
    }
}

#[tokio::test]
async fn hundred_row_three_index_commit_uses_hundred_logical_invalidations() {
    let dir = tempfile::tempdir().expect("dir");
    let dedicated = Database::open(dir.path().join("dedicated.redb")).expect("dedicated");
    assert_hundred_row_budget(&dedicated, true).await;

    let host = SharedHost::in_memory().expect("host");
    let shared = Database::open_shared(&host, "res").expect("shared");
    assert_hundred_row_budget(&shared, true).await;

    let mem = Database::in_memory();
    assert_hundred_row_budget(&mem, false).await;
}

#[tokio::test]
async fn receipts_and_restore_journal_emit_no_wakeups_or_watermark_advances() {
    let dir = tempfile::tempdir().expect("dir");
    let db = Database::open(dir.path().join("receipts.redb")).expect("redb");
    db.client()
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT); \
             INSERT INTO items (label) VALUES ('seed')",
            None,
        )
        .await
        .expect("seed");
    let mut all_sub = db.sync_changes().expect("sync_changes");
    let mut local_sub = db
        .subscribe_local_commits()
        .expect("subscribe_local_commits");
    let init_all = all_sub.pending();
    let init_local = local_sub.pending();
    assert!(all_sub.acknowledge(&init_all));
    assert!(local_sub.acknowledge(&init_local));
    let wm_before = db.change_watermark().expect("wm before");
    let rev = db.history_revision().await.expect("rev");

    let pub_cancel = HistoryPublication {
        operation: Uuid::now_v7(),
        expected: rev,
        candidate: rev,
    };
    let resolved = db
        .history_session()
        .resolve_publication(pub_cancel, || ready(Ok(())))
        .await
        .expect("resolve publication");
    assert!(!resolved);

    assert_eq!(db.change_watermark().expect("wm after"), wm_before);
    let work = all_sub.pending();
    assert_eq!(work.invalidations(), []);
    assert_eq!(local_sub.pending().invalidations(), []);
    assert_eq!(
        db.committed_invalidations(&work)
            .await
            .expect("empty selection"),
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: Vec::new(),
        }
    );
    timeout(Duration::from_millis(30), all_sub.changed())
        .await
        .expect_err("all_sub must stay quiet after publication cancel");
    timeout(Duration::from_millis(30), local_sub.changed())
        .await
        .expect_err("local_sub must stay quiet after publication cancel");

    let mem = Database::in_memory();
    let mut mem_all = mem.sync_changes().expect("mem sync_changes");
    let mut mem_local = mem.subscribe_local_commits().expect("mem local");
    let init_all = mem_all.pending();
    let init_local = mem_local.pending();
    assert!(mem_all.acknowledge(&init_all));
    assert!(mem_local.acknowledge(&init_local));

    let saved = mem
        .replace_initial_restore_tag_checked(None, b"journal-v1".to_vec(), || Ok(()))
        .await
        .expect("write journal tag");
    assert!(saved);
    let work = mem_all.pending();
    assert_eq!(work.invalidations(), []);
    assert_eq!(mem_local.pending().invalidations(), []);
    assert_eq!(
        mem.committed_invalidations(&work)
            .await
            .expect("mem empty selection"),
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: Vec::new(),
        }
    );
    timeout(Duration::from_millis(30), mem_all.changed())
        .await
        .expect_err("mem_all must stay quiet after journal write");
    timeout(Duration::from_millis(30), mem_local.changed())
        .await
        .expect_err("mem_local must stay quiet after journal write");
}

async fn sync_pair(a: &Database, b: &Database, sel_a: SyncSelection, sel_b: SyncSelection) {
    let (a_tx, b_rx) = unbounded_channel();
    let (b_tx, a_rx) = unbounded_channel();
    let mut a_ch = Channel(a_tx, a_rx);
    let mut b_ch = Channel(b_tx, b_rx);
    let cfg = SessionConfig::default();
    let (ra, rb) = tokio::join!(
        a.history_session()
            .exchange_selected(&mut a_ch, &cfg, SyncRole::Initiator, sel_a, || ready(
                Ok(())
            )),
        b.history_session()
            .exchange_selected(&mut b_ch, &cfg, SyncRole::Responder, sel_b, || ready(
                Ok(())
            )),
    );
    ra.expect("left sync");
    rb.expect("right sync");
}

#[allow(
    clippy::too_many_lines,
    reason = "verifies remote sync, no-op sync, and local commit signaling in one flow"
)]
#[tokio::test]
async fn remote_sync_wakes_sync_changes_but_not_local_commits_and_noop_is_silent() {
    let left_dir = tempfile::tempdir().expect("left dir");
    let right_dir = tempfile::tempdir().expect("right dir");
    let left = Database::open(left_dir.path().join("left.redb")).expect("left");
    let right = Database::open(right_dir.path().join("right.redb")).expect("right");

    let inserted = left
        .client()
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT); \
             INSERT INTO items (label) VALUES ('v0') RETURNING id",
            None,
        )
        .await
        .expect("seed left");
    let row_id = *inserted[1].rows[0].values[0].as_uuid().expect("row_id");

    sync_pair(&left, &right, SyncSelection::All, SyncSelection::All).await;

    let mut all_sub = right.sync_changes().expect("right sync_changes");
    let mut local_sub = right
        .subscribe_local_commits()
        .expect("right local commits");
    let init_all = all_sub.pending();
    let init_local = local_sub.pending();
    assert!(all_sub.acknowledge(&init_all));
    assert!(local_sub.acknowledge(&init_local));
    let wm_before = right.change_watermark().expect("wm before remote sync");

    left.client()
        .execute_sql(
            "UPDATE items SET label = 'from-left' WHERE id = $1",
            Some(&uuid_param(row_id)),
        )
        .await
        .expect("update left");

    sync_pair(
        &left,
        &right,
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: vec![SyncKey::Row {
                table: String::from("items"),
                row: row_id,
            }],
        },
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: Vec::new(),
        },
    )
    .await;

    let wm_after = right.change_watermark().expect("wm after remote sync");
    assert_ne!(wm_after, wm_before);
    assert!(
        timeout(Duration::from_millis(100), all_sub.changed())
            .await
            .expect("all_sub wakes on RemoteSync")
    );
    let remote_work = all_sub.pending();
    assert_eq!(
        right
            .committed_invalidations(&remote_work)
            .await
            .expect("remote selection"),
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: vec![SyncKey::Row {
                table: String::from("items"),
                row: row_id,
            }],
        }
    );
    assert!(all_sub.acknowledge(&remote_work));
    assert_eq!(local_sub.pending().invalidations(), []);
    timeout(Duration::from_millis(30), local_sub.changed())
        .await
        .expect_err("local_sub must stay quiet after RemoteSync");

    sync_pair(&left, &right, SyncSelection::All, SyncSelection::All).await;
    assert_eq!(right.change_watermark().expect("wm after noop"), wm_after);
    assert_eq!(all_sub.pending().invalidations(), []);
    timeout(Duration::from_millis(30), all_sub.changed())
        .await
        .expect_err("all_sub must stay quiet after no-op sync");

    right
        .client()
        .execute_sql(
            "UPDATE items SET label = 'from-right' WHERE id = $1",
            Some(&uuid_param(row_id)),
        )
        .await
        .expect("local update right");
    assert!(
        timeout(Duration::from_millis(100), all_sub.changed())
            .await
            .expect("all_sub wakes on LocalClient")
    );
    assert!(
        timeout(Duration::from_millis(100), local_sub.changed())
            .await
            .expect("local_sub wakes on LocalClient")
    );
    let local_work = local_sub.pending();
    assert_eq!(
        right
            .committed_invalidations(&local_work)
            .await
            .expect("local selection"),
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: vec![SyncKey::Row {
                table: String::from("items"),
                row: row_id,
            }],
        }
    );
}

#[tokio::test]
async fn database_committed_invalidations_maps_initial_empty_ddl_and_overflow() {
    let dir = tempfile::tempdir().expect("dir");
    let db = Database::open(dir.path().join("map.redb")).expect("db");
    let client = db.client();
    client
        .execute_sql("CREATE TABLE items (id UUID PRIMARY KEY, label TEXT)", None)
        .await
        .expect("schema");

    let mut sub = db.sync_changes().expect("sync_changes");
    let initial = sub.pending();
    assert_eq!(
        db.committed_invalidations(&initial)
            .await
            .expect("initial selection"),
        SyncSelection::All
    );
    assert!(sub.acknowledge(&initial));

    let empty = sub.pending();
    assert_eq!(
        db.committed_invalidations(&empty)
            .await
            .expect("empty selection"),
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: Vec::new(),
        }
    );
    assert!(sub.acknowledge(&empty));

    client
        .execute_sql("ALTER TABLE items ADD COLUMN note TEXT DEFAULT ''", None)
        .await
        .expect("ddl");
    let ddl_work = sub.pending();
    assert_eq!(
        db.committed_invalidations(&ddl_work)
            .await
            .expect("ddl selection"),
        SyncSelection::All
    );
    assert!(sub.acknowledge(&ddl_work));

    for i in 0..130 {
        client
            .execute_sql(
                &format!("INSERT INTO items (label, note) VALUES ('l-{i}', 'n')"),
                None,
            )
            .await
            .expect("ring overflow insert");
    }
    let overflow = sub.pending();
    assert_eq!(
        db.committed_invalidations(&overflow)
            .await
            .expect("overflow selection"),
        SyncSelection::All
    );
    assert!(sub.acknowledge(&overflow));

    let inserted = client
        .execute_sql(
            "INSERT INTO items (label, note) VALUES ('after', 'ok') RETURNING id",
            None,
        )
        .await
        .expect("post-overflow insert");
    let row_id = *inserted[0].rows[0].values[0].as_uuid().expect("row id");
    let recovered = sub.pending();
    assert_eq!(
        db.committed_invalidations(&recovered)
            .await
            .expect("recovered selection"),
        SyncSelection::Selected {
            tables: Vec::new(),
            rows: vec![SyncKey::Row {
                table: String::from("items"),
                row: row_id,
            }],
        }
    );
}
