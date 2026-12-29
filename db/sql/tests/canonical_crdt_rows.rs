#![cfg(all(feature = "sql", feature = "in-memory", feature = "validated-history"))]

use core::future::ready;
use std::io;

use ofdb_sql::{
    Database, HistoryRecord, QueryParams, Value,
    history::{
        HistoryPublication, MAX_MESSAGE_BYTES, SessionConfig, SyncKey, SyncRole, SyncTransport,
    },
};
use tokio::sync::mpsc;
use uuid::Uuid;

fn uuid_param(id: Uuid) -> QueryParams {
    QueryParams::Positional(vec![Value::Uuid(id)])
}

fn ascii_payload(seed: u64, len: usize) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut state = seed;
    let mut out = String::with_capacity(len);
    for _ in 0..len {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let idx = ((state >> 33) as usize) % ALPHABET.len();
        out.push(ALPHABET[idx] as char);
    }
    out
}

struct MemoryTransport {
    tx: mpsc::UnboundedSender<Vec<u8>>,
    rx: mpsc::UnboundedReceiver<Vec<u8>>,
}

impl MemoryTransport {
    fn pair() -> (Self, Self) {
        let (left_tx, right_rx) = mpsc::unbounded_channel();
        let (right_tx, left_rx) = mpsc::unbounded_channel();
        (
            Self {
                tx: left_tx,
                rx: left_rx,
            },
            Self {
                tx: right_tx,
                rx: right_rx,
            },
        )
    }
}

impl SyncTransport for MemoryTransport {
    type Error = io::Error;

    fn send(&mut self, frame: Vec<u8>) -> impl Future<Output = Result<(), Self::Error>> {
        ready(
            self.tx
                .send(frame)
                .map_err(|error| io::Error::new(io::ErrorKind::BrokenPipe, error.to_string())),
        )
    }

    async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
        self.rx
            .recv()
            .await
            .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "peer closed"))
    }
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "end-to-end test exercises seeding, compaction, divergent merges, and ComparePublish"
)]
async fn compare_publish_succeeds_after_concurrent_merges_and_compaction() {
    let left = Database::in_memory();
    let right = Database::in_memory();
    let inserted = left
        .client()
        .execute_sql(
            "CREATE TABLE items (id UUID PRIMARY KEY, a TEXT, b TEXT, envelope TEXT); \
             INSERT INTO items (a, b, envelope) VALUES ('a0', 'b0', 'env0') RETURNING id",
            None,
        )
        .await
        .expect("seed left");
    let Value::Uuid(row_id) = inserted[1].rows[0].values[0] else {
        panic!("expected UUID primary key");
    };
    let seed = left.export_history().await.expect("export seed");
    right.import_history(seed).await.expect("seed right");

    let remote = Database::in_memory();
    let right_before_a = right.export_history().await.expect("snapshot right base");

    for step in 0..105 {
        left.client()
            .execute_sql(
                &format!("UPDATE items SET a = 'a-{step}' WHERE id = $1"),
                Some(&uuid_param(row_id)),
            )
            .await
            .expect("left update");
    }
    right
        .client()
        .execute_sql(
            "UPDATE items SET b = 'b-1' WHERE id = $1",
            Some(&uuid_param(row_id)),
        )
        .await
        .expect("right update");

    let left_after = left.export_history().await.expect("export compacted left");
    let right_after = right
        .export_history()
        .await
        .expect("export uncompacted right");
    remote
        .import_history(left_after.clone())
        .await
        .expect("seed remote with compacted left");

    let uncompacted_copy = Database::in_memory();
    uncompacted_copy
        .import_history(right_before_a)
        .await
        .expect("seed uncompacted copy");
    uncompacted_copy
        .import_history(right_after.clone())
        .await
        .expect("apply right edit");
    uncompacted_copy
        .import_history(left_after.clone())
        .await
        .expect("merge left into uncompacted copy");

    left.import_history(right_after)
        .await
        .expect("merge right into left");
    right
        .import_history(left_after)
        .await
        .expect("merge left into right");

    assert_eq!(
        left.history_revision().await.expect("left rev"),
        right.history_revision().await.expect("right rev")
    );
    assert_eq!(
        left.history_manifest().await.expect("left manifest"),
        right.history_manifest().await.expect("right manifest")
    );
    assert_eq!(
        left.history_revision().await.expect("left rev"),
        uncompacted_copy.history_revision().await.expect("copy rev")
    );

    let key = ofdb_sql::Row::new(vec![Value::Uuid(row_id)]);
    for db in [&left, &right] {
        let rows = db
            .client()
            .execute_sql("SELECT a, b FROM items", None)
            .await
            .expect("select merged row");
        assert_eq!(
            rows[0].rows[0].values,
            vec![Value::from("a-104"), Value::from("b-1")]
        );
        assert_eq!(
            db.client()
                .row_conflicts("items", &key)
                .await
                .expect("row conflicts"),
            [] as [String; 0]
        );
    }

    let publication = HistoryPublication {
        operation: Uuid::now_v7(),
        expected: remote.history_revision().await.expect("expected rev"),
        candidate: uncompacted_copy
            .history_revision()
            .await
            .expect("candidate rev"),
    };
    remote
        .history_session()
        .publish_stage(&uncompacted_copy, Some(publication), || Ok(()))
        .await
        .expect("compare publish succeeds across compaction states");
    assert!(
        remote
            .history_session()
            .resolve_local_publication(publication, || Ok(()))
            .await
            .expect("check local publication receipt")
    );
    assert_eq!(
        remote.history_revision().await.expect("remote rev"),
        left.history_revision().await.expect("left rev")
    );
}

#[tokio::test]
async fn deleting_oversized_row_reclaims_tombstone_and_keeps_replica_syncable() {
    let source = Database::in_memory();
    let dest = Database::in_memory();
    let payload = ascii_payload(1337, 1_600 * 1024);
    let inserted = source
        .client()
        .execute_sql(
            "CREATE TABLE docs (id UUID PRIMARY KEY, owner TEXT NOT NULL, body TEXT NOT NULL)",
            None,
        )
        .await
        .expect("create docs");
    assert_eq!(inserted.len(), 1);
    let inserted = source
        .client()
        .execute_sql(
            "INSERT INTO docs (owner, body) VALUES ('owner-1', $1) RETURNING id",
            Some(&QueryParams::Positional(vec![Value::Text(payload)])),
        )
        .await
        .expect("insert oversized doc");
    let Value::Uuid(row_id) = inserted[0].rows[0].values[0] else {
        panic!("expected UUID primary key");
    };
    let row_key = SyncKey::Row {
        table: String::from("docs"),
        row: row_id,
    };

    let before_delete = source.export_history().await.expect("export oversized");
    let live_unit = before_delete
        .iter()
        .find(|unit| unit.key == row_key)
        .expect("live doc unit");
    assert!(
        live_unit.state.len() > MAX_MESSAGE_BYTES,
        "expected oversized live row > {MAX_MESSAGE_BYTES}, got {}",
        live_unit.state.len()
    );

    source
        .client()
        .execute_sql("DELETE FROM docs WHERE id = $1", Some(&uuid_param(row_id)))
        .await
        .expect("delete oversized doc");
    let after_delete = source.export_history().await.expect("export tombstone");
    let dead_unit = after_delete
        .iter()
        .find(|unit| unit.key == row_key)
        .expect("tombstone unit");
    assert_eq!(dead_unit.state, [] as [u8; 0]);
    assert!(
        dead_unit.metadata.len() < 1024,
        "expected compact tombstone metadata, got {} bytes",
        dead_unit.metadata.len()
    );

    let (mut src_tx, mut dst_tx) = MemoryTransport::pair();
    let config = SessionConfig::default();
    let (src_res, dst_res) = tokio::join!(
        source
            .history_session()
            .exchange(&mut src_tx, &config, SyncRole::Initiator, || ready(Ok(()))),
        dest.history_session()
            .exchange(&mut dst_tx, &config, SyncRole::Responder, || ready(Ok(()))),
    );
    src_res.expect("source sync succeeds");
    dst_res.expect("dest sync succeeds");

    let rows = dest
        .client()
        .execute_sql("SELECT id FROM docs", None)
        .await
        .expect("select docs on dest");
    assert_eq!(rows[0].rows, [] as [ofdb_sql::Row; 0]);
    assert_eq!(
        dest.history_revision().await.expect("dest rev"),
        source.history_revision().await.expect("source rev")
    );
    let policy = [HistoryRecord {
        table: "docs",
        identity: "id",
        stable: &["owner"],
        envelope: &["body"],
        resolve_by: &[],
    }];
    source
        .stage_history(&dest, &policy)
        .await
        .expect("tombstone preserves pk and stable provenance");
}
