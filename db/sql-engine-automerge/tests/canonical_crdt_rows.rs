#![allow(
    clippy::too_many_lines,
    clippy::large_futures,
    reason = "integration tests execute full multi-step CRDT lifecycles"
)]

use core::{
    ops::Bound,
    sync::atomic::{AtomicUsize, Ordering},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
    thread,
};

use automerge::{AutoCommit, ROOT, ReadDoc, legacy::Key, transaction::Transactable};
use btree_automerge::{DocumentChangeKey, DocumentType, hash_heads};
use engine::{
    DocumentDigest, Engine, EngineError, EngineResult, InMemoryKernel, Kernel, MutationMode,
    ReadTransaction, RowCodec, RowReconciler, WriteTransaction,
};
use engine_automerge::{AutomergeRowCodec, RowMetadata, RowSummary};
use futures::{Stream, StreamExt, executor::block_on, pin_mut};
use query::QueryParams;
use sha2::{Digest, Sha256};
use sql_translator::SqlTranslator;
use uuid::Uuid;
use value::{Row, Value};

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

#[derive(Clone, Debug, Default)]
struct ReadCounts {
    get_bytes: BTreeMap<String, usize>,
    scan_bytes: BTreeMap<String, usize>,
    scan_ranges: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, Default)]
struct CountingKernel {
    inner: InMemoryKernel,
    counts: Arc<Mutex<ReadCounts>>,
}

impl CountingKernel {
    fn reset(&self) {
        *self.counts.lock().expect("counts lock") = ReadCounts::default();
    }

    fn get_count(&self, table: &str) -> usize {
        *self
            .counts
            .lock()
            .expect("counts lock")
            .get_bytes
            .get(table)
            .unwrap_or(&0)
    }

    fn scan_range_count(&self, table: &str) -> usize {
        *self
            .counts
            .lock()
            .expect("counts lock")
            .scan_ranges
            .get(table)
            .unwrap_or(&0)
    }
}

struct CountingReadTx {
    inner: <InMemoryKernel as Kernel>::ReadTransaction,
    counts: Arc<Mutex<ReadCounts>>,
}

struct CountingWriteTx {
    inner: <InMemoryKernel as Kernel>::WriteTransaction,
    counts: Arc<Mutex<ReadCounts>>,
}

impl Kernel for CountingKernel {
    type ReadTransaction = CountingReadTx;
    type WriteTransaction = CountingWriteTx;

    fn subscribe_changes(&self) -> Option<btree::ChangeSubscription> {
        Some(self.inner.subscribe_changes())
    }

    fn subscribe_local_commits(&self) -> Option<btree::ChangeSubscription> {
        Some(self.inner.subscribe_local_commits())
    }

    fn change_signal(&self) -> Option<btree::ChangeSignal> {
        Some(self.inner.change_signal())
    }

    async fn read_transaction(&self) -> EngineResult<Self::ReadTransaction> {
        Ok(CountingReadTx {
            inner: self.inner.read_transaction().await?,
            counts: Arc::clone(&self.counts),
        })
    }

    async fn write_transaction(&self) -> EngineResult<Self::WriteTransaction> {
        Ok(CountingWriteTx {
            inner: self.inner.write_transaction().await?,
            counts: Arc::clone(&self.counts),
        })
    }
}

impl ReadTransaction for CountingReadTx {
    async fn get_bytes(&self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        *self
            .counts
            .lock()
            .expect("counts lock")
            .get_bytes
            .entry(table.to_owned())
            .or_default() += 1;
        self.inner.get_bytes(table, key).await
    }

    fn scan_bytes<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + Send + 'a {
        *self
            .counts
            .lock()
            .expect("counts lock")
            .scan_bytes
            .entry(table.to_owned())
            .or_default() += 1;
        self.inner.scan_bytes(table)
    }

    fn scan_bytes_range<'a>(
        &'a self,
        table: &'a str,
        range: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + Send + 'a {
        *self
            .counts
            .lock()
            .expect("counts lock")
            .scan_ranges
            .entry(table.to_owned())
            .or_default() += 1;
        self.inner.scan_bytes_range(table, range)
    }
}

impl ReadTransaction for CountingWriteTx {
    async fn get_bytes(&self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        *self
            .counts
            .lock()
            .expect("counts lock")
            .get_bytes
            .entry(table.to_owned())
            .or_default() += 1;
        self.inner.get_bytes(table, key).await
    }

    fn scan_bytes<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + Send + 'a {
        *self
            .counts
            .lock()
            .expect("counts lock")
            .scan_bytes
            .entry(table.to_owned())
            .or_default() += 1;
        self.inner.scan_bytes(table)
    }

    fn scan_bytes_range<'a>(
        &'a self,
        table: &'a str,
        range: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + Send + 'a {
        *self
            .counts
            .lock()
            .expect("counts lock")
            .scan_ranges
            .entry(table.to_owned())
            .or_default() += 1;
        self.inner.scan_bytes_range(table, range)
    }
}

impl WriteTransaction for CountingWriteTx {
    fn ensure_table(&mut self, table: &str) -> impl Future<Output = EngineResult<()>> + Send {
        self.inner.ensure_table(table)
    }

    fn drop_table(&mut self, table: &str) -> impl Future<Output = EngineResult<()>> + Send {
        self.inner.drop_table(table)
    }

    fn put_bytes(
        &mut self,
        table: &str,
        key: Vec<u8>,
        value: Vec<u8>,
    ) -> impl Future<Output = EngineResult<()>> + Send {
        self.inner.put_bytes(table, key, value)
    }

    fn remove_bytes(
        &mut self,
        table: &str,
        key: &[u8],
    ) -> impl Future<Output = EngineResult<Option<Vec<u8>>>> + Send {
        self.inner.remove_bytes(table, key)
    }

    fn set_commit_origin(&mut self, origin: btree::CommitOrigin) {
        self.inner.set_commit_origin(origin);
    }

    fn mark_derived_table(&mut self, table: &str) {
        self.inner.mark_derived_table(table);
    }

    fn set_key_invalidation(
        &mut self,
        table: &str,
        physical_key: &[u8],
        logical_key: Option<Vec<u8>>,
    ) {
        self.inner
            .set_key_invalidation(table, physical_key, logical_key);
    }

    fn commit(self) -> impl Future<Output = EngineResult<()>> + Send {
        self.inner.commit()
    }

    fn rollback(self) -> impl Future<Output = EngineResult<()>> + Send {
        self.inner.rollback()
    }
}

#[test]
fn next_actor_is_unique_across_codecs_and_concurrent_calls() {
    let left = Arc::new(AutomergeRowCodec::new());
    let right = Arc::new(AutomergeRowCodec::new());
    assert_ne!(left.next_actor(), right.next_actor());

    let seen = Arc::new(Mutex::new(BTreeSet::new()));
    let count = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let codec = Arc::clone(&left);
        let seen = Arc::clone(&seen);
        let count = Arc::clone(&count);
        handles.push(thread::spawn(move || {
            for _ in 0..64 {
                let actor = codec.next_actor();
                assert!(
                    seen.lock()
                        .expect("seen lock")
                        .insert(actor.to_bytes().to_vec()),
                    "next_actor emitted a duplicate ActorId"
                );
                count.fetch_add(1, Ordering::Relaxed);
            }
        }));
    }
    for handle in handles {
        handle.join().expect("actor thread completes");
    }
    assert_eq!(count.load(Ordering::Relaxed), 256);
}

#[test]
fn default_live_metadata_encodes_identically_to_absent_metadata() {
    let default_bytes = RowMetadata::default()
        .to_canonical_bytes()
        .expect("canonical default metadata");
    assert_eq!(default_bytes, [] as [u8; 0]);
    let heads = [[7u8; 32]];
    assert_eq!(
        DocumentDigest::from_heads_and_metadata(&heads, &default_bytes),
        DocumentDigest::from_heads_and_metadata(&heads, &[])
    );
}

#[test]
fn concurrent_disjoint_column_updates_skip_columns_layout_rewrite_and_have_zero_conflicts() {
    block_on(async {
        let left_kernel = InMemoryKernel::new();
        let right_kernel = InMemoryKernel::new();
        let left = Engine::new(left_kernel.clone(), AutomergeRowCodec::new());
        let right = Engine::new(right_kernel.clone(), AutomergeRowCodec::new());

        let inserted = left
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, a TEXT, b TEXT); \
                 INSERT INTO items (a, b) VALUES ('a0', 'b0') RETURNING id",
                &SqlTranslator,
            )
            .await
            .expect("seed left");
        let row_id = *inserted[1].rows[0].values[0].as_uuid().expect("row uuid");

        let right_codec = AutomergeRowCodec::new();
        let left_codec = AutomergeRowCodec::new();
        let seed_state = left
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_state(tx, "items", row_id, usize::MAX).await })
            })
            .await
            .expect("export seed")
            .expect("seed state");
        right
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, a TEXT, b TEXT)",
                &SqlTranslator,
            )
            .await
            .expect("create right schema");
        let mut rtx = right_kernel.write_transaction().await.expect("right tx");
        right_codec
            .merge_state(&mut rtx, "items", row_id, &seed_state)
            .await
            .expect("seed right row");
        rtx.commit().await.expect("commit right seed");

        let mut ldoc_before = AutoCommit::load(&seed_state).expect("load seed");
        let columns_writes_before = ldoc_before
            .get_changes(&[])
            .into_iter()
            .filter(|c| {
                c.decode()
                    .operations
                    .iter()
                    .any(|op| matches!(&op.key, Key::Map(k) if k == "\0engine_columns"))
            })
            .count();
        assert_eq!(columns_writes_before, 1);

        left.translate_and_execute_with_params(
            "UPDATE items SET a = 'a1' WHERE id = $1",
            Some(&uuid_param(row_id)),
            &SqlTranslator,
        )
        .await
        .expect("update left a");
        right
            .translate_and_execute_with_params(
                "UPDATE items SET b = 'b1' WHERE id = $1",
                Some(&uuid_param(row_id)),
                &SqlTranslator,
            )
            .await
            .expect("update right b");

        let right_state = right
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_state(tx, "items", row_id, usize::MAX).await })
            })
            .await
            .expect("export right")
            .expect("right state");
        let mut ltx = left_kernel
            .write_transaction()
            .await
            .expect("left merge tx");
        left_codec
            .merge_state(&mut ltx, "items", row_id, &right_state)
            .await
            .expect("merge right into left");
        ltx.commit().await.expect("commit left merge");

        let merged_state = left
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_state(tx, "items", row_id, usize::MAX).await })
            })
            .await
            .expect("export merged")
            .expect("merged state");
        let mut merged_doc = AutoCommit::load(&merged_state).expect("load merged");
        for key in merged_doc.keys(ROOT) {
            assert_eq!(
                merged_doc.get_all(ROOT, &key).expect("get_all").len(),
                1,
                "unexpected conflict on root key {key}"
            );
        }
        let columns_writes_after = merged_doc
            .get_changes(&[])
            .into_iter()
            .filter(|c| {
                c.decode()
                    .operations
                    .iter()
                    .any(|op| matches!(&op.key, Key::Map(k) if k == "\0engine_columns"))
            })
            .count();
        assert_eq!(columns_writes_after, 1);

        left.translate_and_execute(
            "ALTER TABLE items ADD COLUMN c TEXT DEFAULT 'c0'",
            &SqlTranslator,
        )
        .await
        .expect("alter table");
        left.translate_and_execute_with_params(
            "UPDATE items SET a = 'a2' WHERE id = $1",
            Some(&uuid_param(row_id)),
            &SqlTranslator,
        )
        .await
        .expect("update after alter");
        let altered_state = left
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_state(tx, "items", row_id, usize::MAX).await })
            })
            .await
            .expect("export altered")
            .expect("altered state");
        let mut altered_doc = AutoCommit::load(&altered_state).expect("load altered");
        let columns_writes_after_alter = altered_doc
            .get_changes(&[])
            .into_iter()
            .filter(|c| {
                c.decode()
                    .operations
                    .iter()
                    .any(|op| matches!(&op.key, Key::Map(k) if k == "\0engine_columns"))
            })
            .count();
        assert_eq!(columns_writes_after_alter, 2);
    });
}

#[test]
fn merge_row_combines_schema_stamp_and_incoming_delta_with_matching_chunk_hash() {
    block_on(async {
        let kernel = InMemoryKernel::new();
        let codec = AutomergeRowCodec::new();
        let engine = Engine::new(kernel.clone(), AutomergeRowCodec::new());
        engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT)",
                &SqlTranslator,
            )
            .await
            .expect("create schema");
        let row_id = Uuid::now_v7();
        let mut base = AutoCommit::new().with_actor(codec.next_actor());
        let layout: Vec<(String, Value)> = vec![
            ("id".to_owned(), Value::Null),
            ("label".to_owned(), Value::Null),
        ];
        base.put(
            ROOT,
            "\0engine_columns",
            automerge::ScalarValue::Bytes(postcard::to_allocvec(&layout).expect("layout")),
        )
        .expect("put layout");
        base.put(
            ROOT,
            "id",
            automerge::ScalarValue::Bytes(postcard::to_allocvec(&Value::Uuid(row_id)).expect("id")),
        )
        .expect("put id");
        base.put(
            ROOT,
            "label",
            automerge::ScalarValue::Bytes(
                postcard::to_allocvec(&Value::from("v1")).expect("label"),
            ),
        )
        .expect("put label");
        let base_heads = base.get_heads();
        let mut tx = kernel.write_transaction().await.expect("seed tx");
        let id_bytes = row_id.as_bytes().to_vec();
        let snap_key =
            DocumentChangeKey::new_snapshot(id_bytes.clone(), hash_heads(base_heads.clone()))
                .encode_ordered();
        tx.put_bytes("items", snap_key, base.save())
            .await
            .expect("put raw snapshot without schema stamp");
        let summary = RowSummary {
            heads: base_heads.iter().map(|h| h.0).collect(),
            metadata: RowMetadata::default(),
            delta_count: 1,
            delta_bytes: base.save().len() as u64,
        };
        tx.put_bytes(
            "items",
            DocumentChangeKey::new_summary(id_bytes.clone()).encode_ordered(),
            postcard::to_allocvec(&summary).expect("summary"),
        )
        .await
        .expect("put summary");
        tx.commit().await.expect("commit seed");

        base.set_actor(codec.next_actor());
        base.put(
            ROOT,
            "label",
            automerge::ScalarValue::Bytes(
                postcard::to_allocvec(&Value::from("v2")).expect("label v2"),
            ),
        )
        .expect("update label");
        let delta = base.save_after(&base_heads);
        let mut encoded = Vec::with_capacity(4 + delta.len());
        encoded.extend_from_slice(&2u32.to_be_bytes());
        encoded.extend_from_slice(&delta);

        let mut tx = kernel.write_transaction().await.expect("merge tx");
        let (_, merged) = codec
            .merge_row(&mut tx, "items", row_id, &encoded)
            .await
            .expect("merge_row");
        let merged = merged.expect("live row");
        assert_eq!(merged.values[1], Value::from("v2"));
        tx.commit().await.expect("commit merge");

        let rtx = kernel.read_transaction().await.expect("inspect tx");
        let entries = rtx.scan_bytes_range(
            "items",
            (
                Bound::Included(DocumentChangeKey::min_for_id(id_bytes.clone()).encode_ordered()),
                Bound::Included(DocumentChangeKey::max_for_id(id_bytes.clone()).encode_ordered()),
            ),
        );
        pin_mut!(entries);
        let mut incrementals = Vec::new();
        while let Some(entry) = entries.next().await {
            let (k, v) = entry.expect("entry");
            let dk = DocumentChangeKey::decode_ordered(&k).expect("key");
            if dk.r#type() == DocumentType::Incremental {
                incrementals.push((dk, v));
            }
        }
        assert_eq!(incrementals.len(), 1);
        let expected_hash: [u8; 32] = Sha256::digest(&incrementals[0].1).into();
        assert_eq!(incrementals[0].0.change_hash(), &expected_hash);

        let reloaded = codec
            .export_state(&rtx, "items", row_id, usize::MAX)
            .await
            .expect("export")
            .expect("state");
        let doc = AutoCommit::load(&reloaded).expect("load reloaded");
        assert!(doc.get(ROOT, "\0engine_schema").expect("schema").is_some());
        let row = codec
            .get_row(&rtx, "items", &row_id)
            .await
            .expect("get_row")
            .expect("live");
        assert_eq!(row.values[1], Value::from("v2"));
    });
}

#[test]
fn row_summary_tracks_writes_and_scans_skip_tombstones_and_point_gets() {
    block_on(async {
        let kernel = CountingKernel::default();
        let codec = AutomergeRowCodec::new();
        let engine = Engine::new(kernel.clone(), AutomergeRowCodec::new());

        let inserted = engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT, body TEXT); \
                 INSERT INTO items (label, body) VALUES ('live', 'payload-1') RETURNING id; \
                 INSERT INTO items (label, body) VALUES ('dead', 'payload-2') RETURNING id",
                &SqlTranslator,
            )
            .await
            .expect("seed items");
        let live_id = *inserted[1].rows[0].values[0].as_uuid().expect("live uuid");
        let dead_id = *inserted[2].rows[0].values[0].as_uuid().expect("dead uuid");

        let rtx = kernel.read_transaction().await.expect("summary read");
        let live_summary = AutomergeRowCodec::read_row_summary(&rtx, "items", &live_id)
            .await
            .expect("read live summary")
            .expect("live summary exists");
        assert_eq!(live_summary.delta_count, 1);
        assert!(live_summary.delta_bytes > 0);
        assert_ne!(live_summary.heads, [] as [[u8; 32]; 0]);
        assert!(!live_summary.metadata.deleted);
        drop(rtx);

        engine
            .translate_and_execute_with_params(
                "UPDATE items SET label = 'live-2' WHERE id = $1",
                Some(&uuid_param(live_id)),
                &SqlTranslator,
            )
            .await
            .expect("update live");
        let rtx = kernel.read_transaction().await.expect("updated summary");
        let updated_summary = AutomergeRowCodec::read_row_summary(&rtx, "items", &live_id)
            .await
            .expect("read updated summary")
            .expect("updated summary exists");
        assert_eq!(updated_summary.delta_count, 2);
        assert!(updated_summary.delta_bytes > live_summary.delta_bytes);
        assert_ne!(updated_summary.heads, live_summary.heads);
        drop(rtx);

        engine
            .translate_and_execute_with_params(
                "DELETE FROM items WHERE id = $1",
                Some(&uuid_param(dead_id)),
                &SqlTranslator,
            )
            .await
            .expect("delete dead");
        let rtx = kernel.read_transaction().await.expect("deleted summary");
        let dead_summary = AutomergeRowCodec::read_row_summary(&rtx, "items", &dead_id)
            .await
            .expect("read dead summary")
            .expect("dead summary exists");
        assert_eq!(dead_summary.delta_count, 0);
        assert_eq!(dead_summary.delta_bytes, 0);
        assert_eq!(dead_summary.heads, [] as [[u8; 32]; 0]);
        assert!(dead_summary.metadata.deleted);
        drop(rtx);

        let mut wtx = kernel.write_transaction().await.expect("corrupt tx");
        let dead_snap = DocumentChangeKey::new_snapshot(dead_id.as_bytes().to_vec(), [9u8; 32])
            .encode_ordered();
        wtx.put_bytes("items", dead_snap, b"not-automerge".to_vec())
            .await
            .expect("inject corrupt snapshot under deleted row");
        wtx.commit().await.expect("commit corrupt snapshot");

        kernel.reset();
        let rtx = kernel.read_transaction().await.expect("scan read");
        let rows: Vec<_> = codec
            .scan_rows(&rtx, "items", None)
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .collect::<EngineResult<Vec<_>>>()
            .expect("scan_rows skips deleted corrupt chunk");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, live_id);
        assert_eq!(kernel.get_count("items"), 0);

        kernel.reset();
        let states: Vec<_> = codec
            .scan_row_states(&rtx, "items")
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .collect::<EngineResult<Vec<_>>>()
            .expect("scan_row_states reads tombstone summary without loading corrupt chunk");
        assert_eq!(states.len(), 2);
        assert!(
            states
                .iter()
                .any(|(id, _, deleted)| *id == live_id && !*deleted)
        );
        assert!(
            states
                .iter()
                .any(|(id, _, deleted)| *id == dead_id && *deleted)
        );
        assert_eq!(kernel.get_count("items"), 0);

        kernel.reset();
        let digests = codec
            .row_digests(&rtx, "items")
            .await
            .expect("row_digests reads summaries only");
        assert_eq!(digests.len(), 2);
        assert_eq!(kernel.get_count("items"), 0);
        drop(rtx);

        let mut wtx = kernel.write_transaction().await.expect("corrupt live tx");
        let live_snap = DocumentChangeKey::new_snapshot(live_id.as_bytes().to_vec(), [8u8; 32])
            .encode_ordered();
        wtx.put_bytes("items", live_snap, b"not-automerge-live".to_vec())
            .await
            .expect("inject corrupt snapshot under live row with valid summary");
        wtx.commit().await.expect("commit corrupt live");
        let rtx = kernel.read_transaction().await.expect("digest read");
        let digests_with_corrupt = codec
            .row_digests(&rtx, "items")
            .await
            .expect("row_digests never loads Automerge when Summary exists");
        assert_eq!(digests_with_corrupt, digests);
    });
}

#[test]
fn canonical_digests_and_revisions_match_across_merge_order_and_compaction() {
    block_on(async {
        let left_kernel = InMemoryKernel::new();
        let right_kernel = InMemoryKernel::new();
        let left_codec =
            AutomergeRowCodec::with_compaction_policy(btree_automerge::ThresholdPolicy {
                threshold_count: 2,
                threshold_bytes: 1,
            });
        let right_codec =
            AutomergeRowCodec::with_compaction_policy(btree_automerge::ThresholdPolicy {
                threshold_count: 1000,
                threshold_bytes: 100 * 1024 * 1024,
            });
        let left = Engine::new(left_kernel.clone(), left_codec);
        let right = Engine::new(right_kernel.clone(), right_codec);

        let inserted = left
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, a TEXT, b TEXT); \
                 INSERT INTO items (a, b) VALUES ('a0', 'b0') RETURNING id",
                &SqlTranslator,
            )
            .await
            .expect("seed left");
        let row_id = *inserted[1].rows[0].values[0].as_uuid().expect("row id");
        right
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, a TEXT, b TEXT)",
                &SqlTranslator,
            )
            .await
            .expect("seed right schema");
        let seed_state = left
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_state(tx, "items", row_id, usize::MAX).await })
            })
            .await
            .expect("export seed")
            .expect("seed");
        let mut rtx = right_kernel.write_transaction().await.expect("right tx");
        AutomergeRowCodec::new()
            .merge_state(&mut rtx, "items", row_id, &seed_state)
            .await
            .expect("seed right row");
        rtx.commit().await.expect("commit right");

        left.translate_and_execute_with_params(
            "UPDATE items SET a = 'a1' WHERE id = $1",
            Some(&uuid_param(row_id)),
            &SqlTranslator,
        )
        .await
        .expect("left update a1");
        left.translate_and_execute_with_params(
            "UPDATE items SET a = 'a2' WHERE id = $1",
            Some(&uuid_param(row_id)),
            &SqlTranslator,
        )
        .await
        .expect("left update a2");
        right
            .translate_and_execute_with_params(
                "UPDATE items SET b = 'b1' WHERE id = $1",
                Some(&uuid_param(row_id)),
                &SqlTranslator,
            )
            .await
            .expect("right update b1");

        let left_state = left
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_state(tx, "items", row_id, usize::MAX).await })
            })
            .await
            .expect("left state")
            .expect("state");
        let right_state = right
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_state(tx, "items", row_id, usize::MAX).await })
            })
            .await
            .expect("right state")
            .expect("state");

        let mut ltx = left_kernel.write_transaction().await.expect("ltx");
        AutomergeRowCodec::new()
            .merge_state(&mut ltx, "items", row_id, &right_state)
            .await
            .expect("merge right into left");
        ltx.commit().await.expect("commit ltx");

        let mut rtx = right_kernel.write_transaction().await.expect("rtx");
        AutomergeRowCodec::new()
            .merge_state(&mut rtx, "items", row_id, &left_state)
            .await
            .expect("merge left into right");
        rtx.commit().await.expect("commit rtx");

        let left_digest = left
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.row_digests(tx, "items").await })
            })
            .await
            .expect("left digests");
        let right_digest = right
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.row_digests(tx, "items").await })
            })
            .await
            .expect("right digests");
        assert_eq!(left_digest, right_digest);
    });
}

#[test]
fn single_load_mutate_row_batch_apply_changes_and_compaction_invalidation() {
    block_on(async {
        let kernel = CountingKernel::default();
        let codec = AutomergeRowCodec::with_compaction_policy(btree_automerge::ThresholdPolicy {
            threshold_count: 5,
            threshold_bytes: 0,
        });
        let engine = Engine::new(
            kernel.clone(),
            AutomergeRowCodec::with_compaction_policy(btree_automerge::ThresholdPolicy {
                threshold_count: 5,
                threshold_bytes: 0,
            }),
        );
        let inserted = engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT); \
                 INSERT INTO items (label) VALUES ('v0') RETURNING id",
                &SqlTranslator,
            )
            .await
            .expect("seed");
        let row_id = *inserted[1].rows[0].values[0].as_uuid().expect("row id");

        kernel.reset();
        let mut wtx = kernel.write_transaction().await.expect("mutate tx");
        let (old, new, _) = codec
            .mutate_row(
                &mut wtx,
                "items",
                row_id,
                &Row::new(vec![Value::Uuid(row_id), Value::from("v1")]),
                &[1],
                MutationMode::Write,
                None,
            )
            .await
            .expect("mutate_row");
        wtx.commit().await.expect("commit mutate");
        assert_eq!(old.expect("old").values[1], Value::from("v0"));
        assert_eq!(new.expect("new").values[1], Value::from("v1"));
        assert_eq!(kernel.scan_range_count("items"), 1);

        let base_state = engine
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_state(tx, "items", row_id, usize::MAX).await })
            })
            .await
            .expect("export base")
            .expect("base state");
        let mut doc = AutoCommit::load(&base_state).expect("load base");
        let mut incoming = Vec::new();
        for step in 1..=10 {
            doc.set_actor(codec.next_actor());
            let prev = doc.get_heads();
            doc.put(
                ROOT,
                "label",
                automerge::ScalarValue::Bytes(
                    postcard::to_allocvec(&Value::from(format!("batch-{step}"))).expect("encode"),
                ),
            )
            .expect("put batch step");
            let payload = doc.save_after(&prev);
            let change = automerge::Change::from_bytes(payload.clone()).expect("single change");
            incoming.push((engine::DocumentChangeId(change.hash().0.to_vec()), payload));
        }
        let borrowed: Vec<_> = incoming
            .iter()
            .map(|(id, payload)| (id.clone(), payload.as_slice()))
            .collect();
        kernel.reset();
        let mut wtx = kernel.write_transaction().await.expect("batch tx");
        codec
            .apply_changes(&mut wtx, "items", row_id, &borrowed)
            .await
            .expect("apply_changes");
        wtx.commit().await.expect("commit batch");
        assert_eq!(kernel.scan_range_count("items"), 1);

        let compact_kernel = InMemoryKernel::new();
        let compact_codec =
            AutomergeRowCodec::with_compaction_policy(btree_automerge::ThresholdPolicy {
                threshold_count: 1000,
                threshold_bytes: 0,
            });
        let compact_engine = Engine::new(compact_kernel.clone(), compact_codec);
        let inserted = compact_engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT); \
                 INSERT INTO items (label) VALUES ('c0') RETURNING id",
                &SqlTranslator,
            )
            .await
            .expect("seed compact");
        let cid = *inserted[1].rows[0].values[0].as_uuid().expect("cid");
        compact_engine
            .translate_and_execute_with_params(
                "UPDATE items SET label = 'c1' WHERE id = $1",
                Some(&uuid_param(cid)),
                &SqlTranslator,
            )
            .await
            .expect("update c1");
        let mut subscription = compact_engine.subscribe_changes().expect("subscribe");
        let initial = subscription.pending();
        assert!(subscription.acknowledge(&initial));
        let mut wtx = compact_kernel
            .write_transaction()
            .await
            .expect("compact tx");
        assert!(
            AutomergeRowCodec::new()
                .compact_row(&mut wtx, "items", &cid)
                .await
                .expect("compact_row")
        );
        wtx.commit().await.expect("commit compaction");
        let work = subscription.pending();
        let logical = engine_automerge::committed_invalidations(&compact_engine, &work)
            .await
            .expect("committed_invalidations");
        assert!(
            logical.is_empty(),
            "expected no logical invalidations, got {logical:?}"
        );
    });
}

#[test]
fn thousand_updates_compact_bounded_and_oversized_delete_prunes_tombstone() {
    block_on(async {
        let policy = btree_automerge::ThresholdPolicy {
            threshold_count: 50,
            threshold_bytes: 512 * 1024,
        };
        let kernel = InMemoryKernel::new();
        let engine = Engine::new(
            kernel.clone(),
            AutomergeRowCodec::with_compaction_policy(policy),
        );
        let inserted = engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, idx TEXT, body TEXT); \
                 CREATE INDEX idx_items_idx ON items (idx); \
                 INSERT INTO items (idx, body) VALUES ('k1', 'init') RETURNING id",
                &SqlTranslator,
            )
            .await
            .expect("seed");
        let row_id = *inserted[2].rows[0].values[0].as_uuid().expect("row id");
        let id_bytes = row_id.as_bytes().to_vec();

        let marker_drop = Uuid::now_v7();
        let mut wtx = kernel.write_transaction().await.expect("seed metadata tx");
        let mut seeded_summary = AutomergeRowCodec::read_row_summary(&wtx, "items", &row_id)
            .await
            .expect("read seed summary")
            .expect("seed summary exists");
        seeded_summary.metadata.observed_drops = vec![marker_drop];
        wtx.put_bytes(
            "items",
            DocumentChangeKey::new_summary(id_bytes.clone()).encode_ordered(),
            seeded_summary.to_bytes().expect("encode summary"),
        )
        .await
        .expect("write summary with metadata");
        wtx.commit().await.expect("commit metadata");

        for step in 0..1000 {
            engine
                .translate_and_execute_with_params(
                    &format!("UPDATE items SET body = 'v-{step}' WHERE id = $1"),
                    Some(&uuid_param(row_id)),
                    &SqlTranslator,
                )
                .await
                .expect("update step");
        }
        let rtx = kernel.read_transaction().await.expect("count entries");
        let entries: Vec<_> = rtx
            .scan_bytes_range(
                "items",
                (
                    Bound::Included(
                        DocumentChangeKey::min_for_id(id_bytes.clone()).encode_ordered(),
                    ),
                    Bound::Included(
                        DocumentChangeKey::max_for_id(id_bytes.clone()).encode_ordered(),
                    ),
                ),
            )
            .collect::<Vec<_>>()
            .await;
        assert!(
            entries.len() <= 51,
            "expected <= 51 entries after 1000 updates, got {}",
            entries.len()
        );
        let summary_after_updates = AutomergeRowCodec::read_row_summary(&rtx, "items", &row_id)
            .await
            .expect("read summary after 1000 updates")
            .expect("summary exists");
        assert_eq!(
            summary_after_updates.metadata.observed_drops,
            vec![marker_drop]
        );
        drop(rtx);

        let large_body = ascii_payload(42, 2048);
        engine
            .translate_and_execute_with_params(
                &format!("UPDATE items SET body = '{large_body}' WHERE id = $1"),
                Some(&uuid_param(row_id)),
                &SqlTranslator,
            )
            .await
            .expect("write large body");
        engine
            .translate_and_execute_with_params(
                "DELETE FROM items WHERE id = $1",
                Some(&uuid_param(row_id)),
                &SqlTranslator,
            )
            .await
            .expect("delete large row");
        let rtx = kernel.read_transaction().await.expect("inspect tombstone");
        let entries: Vec<_> = rtx
            .scan_bytes_range(
                "items",
                (
                    Bound::Included(
                        DocumentChangeKey::min_for_id(id_bytes.clone()).encode_ordered(),
                    ),
                    Bound::Included(
                        DocumentChangeKey::max_for_id(id_bytes.clone()).encode_ordered(),
                    ),
                ),
            )
            .collect::<Vec<_>>()
            .await;
        assert_eq!(entries.len(), 1);
        let summary = AutomergeRowCodec::read_row_summary(&rtx, "items", &row_id)
            .await
            .expect("summary")
            .expect("tombstone summary");
        assert!(summary.metadata.deleted);
        assert_eq!(summary.heads, [] as [[u8; 32]; 0]);
        assert_eq!(summary.delta_count, 0);
        assert_eq!(summary.delta_bytes, 0);
        assert_eq!(summary.metadata.observed_drops, vec![marker_drop]);
        let claims = summary.metadata.tombstone.expect("tombstone claims");
        assert_eq!(claims.value_for("id"), Some(&Value::Uuid(row_id)));
        assert_eq!(claims.value_for("idx"), Some(&Value::from("k1")));
        assert!(claims.value_for("body").is_none());
        assert!(claims.mutated_columns.iter().any(|c| c == "body"));
        drop(rtx);

        let single_kernel = InMemoryKernel::new();
        let single_codec =
            AutomergeRowCodec::with_compaction_policy(btree_automerge::ThresholdPolicy {
                threshold_count: 50,
                threshold_bytes: 1024,
            });
        let single_engine = Engine::new(single_kernel.clone(), single_codec);
        let big = ascii_payload(99, 2048);
        let inserted = single_engine
            .translate_and_execute(
                &format!(
                    "CREATE TABLE blobs (id UUID PRIMARY KEY, body TEXT); \
                     INSERT INTO blobs (body) VALUES ('{big}') RETURNING id"
                ),
                &SqlTranslator,
            )
            .await
            .expect("insert single large snapshot");
        let big_id = *inserted[1].rows[0].values[0].as_uuid().expect("big id");
        let rtx = single_kernel
            .read_transaction()
            .await
            .expect("read big summary");
        let big_summary = AutomergeRowCodec::read_row_summary(&rtx, "blobs", &big_id)
            .await
            .expect("big summary")
            .expect("big summary exists");
        assert_eq!(big_summary.delta_count, 1);
        assert!(big_summary.delta_bytes > 1024);
        drop(rtx);
        let mut wtx = single_kernel.write_transaction().await.expect("compact tx");
        assert!(
            !AutomergeRowCodec::new()
                .compact_row(&mut wtx, "blobs", &big_id)
                .await
                .expect("compact_row single snapshot")
        );
        wtx.commit().await.expect("commit noop compact");
        let rtx = single_kernel
            .read_transaction()
            .await
            .expect("verify big row");
        let row = AutomergeRowCodec::new()
            .get_row(&rtx, "blobs", &big_id)
            .await
            .expect("get_row")
            .expect("single snapshot preserved");
        assert_eq!(row.values[1], Value::from(big));
    });
}

#[test]
fn tombstone_merge_is_commutative_for_concurrent_edit_and_delete() {
    block_on(async {
        let left_kernel = InMemoryKernel::new();
        let right_kernel = InMemoryKernel::new();
        let left = Engine::new(left_kernel.clone(), AutomergeRowCodec::new());
        let right = Engine::new(right_kernel.clone(), AutomergeRowCodec::new());
        let inserted = left
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, stable TEXT, body TEXT); \
                 INSERT INTO items (stable, body) VALUES ('s1', 'b0') RETURNING id",
                &SqlTranslator,
            )
            .await
            .expect("seed left");
        let row_id = *inserted[1].rows[0].values[0].as_uuid().expect("row id");
        right
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, stable TEXT, body TEXT)",
                &SqlTranslator,
            )
            .await
            .expect("seed right");
        let seed_state = left
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_state(tx, "items", row_id, usize::MAX).await })
            })
            .await
            .expect("export seed")
            .expect("seed state");
        let mut rtx = right_kernel.write_transaction().await.expect("rtx");
        AutomergeRowCodec::new()
            .merge_state(&mut rtx, "items", row_id, &seed_state)
            .await
            .expect("seed right");
        rtx.commit().await.expect("commit right");

        left.translate_and_execute_with_params(
            "UPDATE items SET body = 'edited' WHERE id = $1",
            Some(&uuid_param(row_id)),
            &SqlTranslator,
        )
        .await
        .expect("edit left");
        right
            .translate_and_execute_with_params(
                "DELETE FROM items WHERE id = $1",
                Some(&uuid_param(row_id)),
                &SqlTranslator,
            )
            .await
            .expect("delete right");

        let left_state = left
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_state(tx, "items", row_id, usize::MAX).await })
            })
            .await
            .expect("export left")
            .expect("state");
        let right_meta = right
            .read_transaction(|codec, tx| {
                Box::pin(async move { codec.export_metadata(tx, "items", row_id).await })
            })
            .await
            .expect("export right meta");

        let mut ltx = left_kernel.write_transaction().await.expect("ltx");
        AutomergeRowCodec::new()
            .merge_metadata(&mut ltx, "items", row_id, &right_meta)
            .await
            .expect("merge delete into live");
        ltx.commit().await.expect("commit ltx");

        let mut rtx = right_kernel.write_transaction().await.expect("rtx");
        AutomergeRowCodec::new()
            .merge_state(&mut rtx, "items", row_id, &left_state)
            .await
            .expect("merge live into delete");
        rtx.commit().await.expect("commit rtx");

        let lrtx = left_kernel.read_transaction().await.expect("lrtx");
        let rrtx = right_kernel.read_transaction().await.expect("rrtx");
        let lsum = AutomergeRowCodec::read_row_summary(&lrtx, "items", &row_id)
            .await
            .expect("lsum")
            .expect("present");
        let rsum = AutomergeRowCodec::read_row_summary(&rrtx, "items", &row_id)
            .await
            .expect("rsum")
            .expect("present");
        assert_eq!(lsum, rsum);
        assert!(lsum.metadata.deleted);
        assert_eq!(lsum.delta_count, 0);
        assert_eq!(lsum.delta_bytes, 0);
        assert_eq!(
            lsum.metadata.tombstone.expect("claims").value_for("body"),
            Some(&Value::from("edited"))
        );
    });
}

#[test]
fn writes_reuse_all_four_catalog_tables() {
    block_on(async {
        let kernel = CountingKernel::default();
        let engine = Engine::new(kernel.clone(), AutomergeRowCodec::new());
        engine.translate_and_execute(
            "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT); CREATE INDEX labels ON items (label)",
            &SqlTranslator,
        ).await.expect("indexed table");
        let mut tx = engine.transaction().await.expect("write transaction");
        for (expected, sql) in [
            (1, "INSERT INTO items (label) VALUES ('one')"),
            (0, "INSERT INTO items (label) VALUES ('two'), ('three')"),
            (
                0,
                "INSERT INTO items (label) VALUES ('four'); INSERT INTO items (label) VALUES ('five')",
            ),
            (0, "UPDATE items SET label = 'changed'"),
            (0, "DELETE FROM items"),
        ] {
            kernel.reset();
            tx.translate_and_execute(sql, &SqlTranslator)
                .await
                .expect("write");
            let counts = kernel.counts.lock().expect("counts lock").clone();
            for table in ["tables", "table_fields", "indices", "index_fields"] {
                let reads: usize = [&counts.get_bytes, &counts.scan_bytes, &counts.scan_ranges]
                    .into_iter()
                    .filter_map(|map| map.get(table))
                    .sum();
                assert_eq!(reads, expected, "{sql} reads {table}");
            }
        }
        tx.commit().await.expect("commit");
    });
}

#[test]
fn insert_preserves_existing_rows_and_tombstones_on_uuid_collision() {
    block_on(async {
        let kernel = InMemoryKernel::new();
        let codec = AutomergeRowCodec::new();
        let engine = Engine::new(kernel.clone(), AutomergeRowCodec::new());
        let results = engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT);
             INSERT INTO items (label) VALUES ('original') RETURNING id",
                &SqlTranslator,
            )
            .await
            .expect("seed row");
        let id = *results[1].rows[0].values[0].as_uuid().expect("row id");
        for (deleted, message) in [
            (false, "Primary key already exists"),
            (true, "Primary key was deleted"),
        ] {
            if deleted {
                engine
                    .translate_and_execute("DELETE FROM items", &SqlTranslator)
                    .await
                    .expect("delete row");
            }
            let mut tx = kernel.write_transaction().await.expect("write transaction");
            let before = AutomergeRowCodec::read_row_summary(&tx, "items", &id)
                .await
                .expect("read summary")
                .expect("stored summary");
            assert_eq!(before.metadata.deleted, deleted);
            let error = codec
                .mutate_row(
                    &mut tx,
                    "items",
                    id,
                    &Row::new(vec![Value::Uuid(id), Value::from("replacement")]),
                    &[0, 1],
                    MutationMode::Insert,
                    None,
                )
                .await
                .expect_err("reject reused UUID");
            assert!(matches!(error, EngineError::InvalidQuery(reason) if reason == message));
            assert_eq!(
                AutomergeRowCodec::read_row_summary(&tx, "items", &id)
                    .await
                    .expect("read unchanged summary"),
                Some(before)
            );
            assert_eq!(
                codec
                    .get_row_state(&tx, "items", &id)
                    .await
                    .expect("read unchanged row"),
                Some((
                    Row::new(vec![Value::Uuid(id), Value::from("original")]),
                    deleted
                ))
            );
        }
    });
}
