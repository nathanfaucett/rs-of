#![allow(
    clippy::large_futures,
    clippy::too_many_lines,
    reason = "integration tests execute full multi-step index and sync lifecycles"
)]

use core::ops::Bound;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use automerge::{AutoCommit, ROOT, ScalarValue, transaction::Transactable};
use engine::{
    DocumentChangeId, Engine, EngineError, EngineResult, InMemoryKernel, Kernel, MutationMode,
    MutationSummary, ReadTransaction, RowCodec, RowMutation, RowReconciler, RowTable,
    WriteTransaction,
};
use engine_automerge::AutomergeRowCodec;
use futures::{Stream, StreamExt, executor::block_on, pin_mut};
use query::QueryParams;
use sql_translator::SqlTranslator;
use uuid::Uuid;
use value::{Row, Value};

#[derive(Clone, Debug, Default)]
struct OpCounts {
    get_bytes: BTreeMap<String, usize>,
    scan_bytes: BTreeMap<String, usize>,
    scan_ranges: BTreeMap<String, usize>,
    put_bytes: BTreeMap<String, usize>,
    remove_bytes: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, Default)]
struct CountingKernel {
    inner: InMemoryKernel,
    counts: Arc<Mutex<OpCounts>>,
}

impl CountingKernel {
    fn reset(&self) {
        *self.counts.lock().expect("counts lock") = OpCounts::default();
    }

    fn scan_bytes_count(&self, table: &str) -> usize {
        *self
            .counts
            .lock()
            .expect("counts lock")
            .scan_bytes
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

    fn put_bytes_count(&self, table: &str) -> usize {
        *self
            .counts
            .lock()
            .expect("counts lock")
            .put_bytes
            .get(table)
            .unwrap_or(&0)
    }

    fn remove_bytes_count(&self, table: &str) -> usize {
        *self
            .counts
            .lock()
            .expect("counts lock")
            .remove_bytes
            .get(table)
            .unwrap_or(&0)
    }
}

struct CountingReadTx {
    inner: <InMemoryKernel as Kernel>::ReadTransaction,
    counts: Arc<Mutex<OpCounts>>,
}

struct CountingWriteTx {
    inner: <InMemoryKernel as Kernel>::WriteTransaction,
    counts: Arc<Mutex<OpCounts>>,
}

impl Kernel for CountingKernel {
    type ReadTransaction = CountingReadTx;
    type WriteTransaction = CountingWriteTx;

    fn subscribe_changes(&self) -> Option<btree::ChangeSubscription> {
        Some(self.inner.subscribe_changes())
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
        *self
            .counts
            .lock()
            .expect("counts lock")
            .put_bytes
            .entry(table.to_owned())
            .or_default() += 1;
        self.inner.put_bytes(table, key, value)
    }

    fn remove_bytes(
        &mut self,
        table: &str,
        key: &[u8],
    ) -> impl Future<Output = EngineResult<Option<Vec<u8>>>> + Send {
        *self
            .counts
            .lock()
            .expect("counts lock")
            .remove_bytes
            .entry(table.to_owned())
            .or_default() += 1;
        self.inner.remove_bytes(table, key)
    }

    fn commit(self) -> impl Future<Output = EngineResult<()>> + Send {
        self.inner.commit()
    }

    fn rollback(self) -> impl Future<Output = EngineResult<()>> + Send {
        self.inner.rollback()
    }
}

static NEXT_TS: AtomicU64 = AtomicU64::new(1_700_000_000);

fn fixed_timestamp() -> uuid::Timestamp {
    let secs = NEXT_TS.fetch_add(1, Ordering::Relaxed);
    uuid::Timestamp::from_unix(uuid::NoContext, secs, 0)
}

fn fixed_uuid(secs: u64) -> uuid::Timestamp {
    uuid::Timestamp::from_unix(uuid::NoContext, secs, 0)
}

fn uuid_param(id: Uuid) -> QueryParams {
    QueryParams::Positional(vec![Value::Uuid(id)])
}

#[test]
fn codec_mutation_methods_return_old_and_new_row_deltas() {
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
            .expect("create table");

        let row_id = Uuid::now_v7();
        let v1 = Row::new(vec![Value::Uuid(row_id), Value::from("v1")]);
        let v2 = Row::new(vec![Value::Uuid(row_id), Value::from("v2")]);
        let v3 = Row::new(vec![Value::Uuid(row_id), Value::from("v3")]);
        let v5 = Row::new(vec![Value::Uuid(row_id), Value::from("v5")]);

        let mut tx = kernel.write_transaction().await.expect("tx encode");
        let encoded_v1 = codec
            .encode_row(&tx, "items", &row_id, &v1, &[0, 1])
            .await
            .expect("encode v1");
        let (old, new) = codec
            .merge_row(&mut tx, "items", row_id, &encoded_v1)
            .await
            .expect("merge_row insert");
        assert_eq!((old, new), (None, Some(v1.clone())));
        tx.commit().await.expect("commit insert");

        let mut tx = kernel.write_transaction().await.expect("tx merge v2");
        let encoded_v2 = codec
            .encode_row(&tx, "items", &row_id, &v2, &[1])
            .await
            .expect("encode v2");
        let (old, new) = codec
            .merge_row(&mut tx, "items", row_id, &encoded_v2)
            .await
            .expect("merge_row update");
        assert_eq!((old, new), (Some(v1), Some(v2.clone())));
        tx.commit().await.expect("commit merge v2");

        let state_v2 = engine
            .read_transaction(|reader, rtx| {
                Box::pin(async move { reader.export_state(rtx, "items", row_id, usize::MAX).await })
            })
            .await
            .expect("export v2")
            .expect("v2 state");

        let mut doc = AutoCommit::load(&state_v2).expect("load v2");
        doc.set_actor(codec.next_actor());
        let h2 = doc.get_heads();
        doc.put(
            ROOT,
            "label",
            ScalarValue::Bytes(postcard::to_allocvec(&Value::from("v3")).expect("encode")),
        )
        .expect("put v3");
        let delta_v3 = doc.save_after(&h2);
        let id_v3 = DocumentChangeId(
            automerge::Change::from_bytes(delta_v3.clone())
                .expect("c3")
                .hash()
                .0
                .to_vec(),
        );

        let mut tx = kernel.write_transaction().await.expect("tx apply v3");
        let (old, new) = codec
            .apply_change(&mut tx, "items", row_id, &id_v3, &delta_v3)
            .await
            .expect("apply_change v3");
        assert_eq!((old, new), (Some(v2), Some(v3.clone())));
        let (old, new) = codec
            .apply_change(&mut tx, "items", row_id, &id_v3, &delta_v3)
            .await
            .expect("idempotent replay");
        assert_eq!((old, new), (Some(v3.clone()), Some(v3.clone())));
        tx.commit().await.expect("commit v3");

        let h3 = doc.get_heads();
        doc.put(
            ROOT,
            "label",
            ScalarValue::Bytes(postcard::to_allocvec(&Value::from("v4")).expect("encode")),
        )
        .expect("put v4");
        let delta_v4 = doc.save_after(&h3);
        let id_v4 = DocumentChangeId(
            automerge::Change::from_bytes(delta_v4.clone())
                .expect("c4")
                .hash()
                .0
                .to_vec(),
        );
        let h4 = doc.get_heads();
        doc.put(
            ROOT,
            "label",
            ScalarValue::Bytes(postcard::to_allocvec(&Value::from("v5")).expect("encode")),
        )
        .expect("put v5");
        let delta_v5 = doc.save_after(&h4);
        let id_v5 = DocumentChangeId(
            automerge::Change::from_bytes(delta_v5.clone())
                .expect("c5")
                .hash()
                .0
                .to_vec(),
        );

        let mut tx = kernel.write_transaction().await.expect("tx apply_changes");
        let (old, new) = codec
            .apply_changes(
                &mut tx,
                "items",
                row_id,
                &[(id_v4, delta_v4.as_slice()), (id_v5, delta_v5.as_slice())],
            )
            .await
            .expect("apply_changes");
        assert_eq!((old, new), (Some(v3), Some(v5.clone())));
        tx.commit().await.expect("commit v5");

        let peer_kernel = InMemoryKernel::new();
        let peer_engine = Engine::new(peer_kernel.clone(), AutomergeRowCodec::new());
        peer_engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT)",
                &SqlTranslator,
            )
            .await
            .expect("create peer table");
        let state_v5 = engine
            .read_transaction(|reader, rtx| {
                Box::pin(async move { reader.export_state(rtx, "items", row_id, usize::MAX).await })
            })
            .await
            .expect("export v5")
            .expect("v5 state");
        let mut ptx = peer_kernel.write_transaction().await.expect("peer insert");
        let (old, new) = codec
            .merge_state(&mut ptx, "items", row_id, &state_v2)
            .await
            .expect("merge_state insert");
        assert_eq!(
            (old, new),
            (
                None,
                Some(Row::new(vec![Value::Uuid(row_id), Value::from("v2")]))
            )
        );
        let (old, new) = codec
            .merge_state(&mut ptx, "items", row_id, &state_v5)
            .await
            .expect("merge_state update");
        assert_eq!(
            (old, new),
            (
                Some(Row::new(vec![Value::Uuid(row_id), Value::from("v2")])),
                Some(v5.clone())
            )
        );
        ptx.commit().await.expect("commit peer");

        let mut tx = kernel.write_transaction().await.expect("tx delete");
        let (old, new) = codec
            .delete_row(&mut tx, "items", &row_id)
            .await
            .expect("delete live");
        assert_eq!((old, new), (Some(v5), None));
        let (old, new) = codec
            .delete_row(&mut tx, "items", &row_id)
            .await
            .expect("delete already deleted");
        assert_eq!((old, new), (None, None));
        let (old, new) = codec
            .merge_row(&mut tx, "items", row_id, &encoded_v2)
            .await
            .expect("merge_row on deleted");
        assert_eq!((old, new), (None, None));
        let (old, new) = codec
            .merge_state(&mut tx, "items", row_id, &state_v5)
            .await
            .expect("merge_state on deleted");
        assert_eq!((old, new), (None, None));
        let (old, new) = codec
            .apply_change(&mut tx, "items", row_id, &id_v3, &delta_v3)
            .await
            .expect("apply_change on deleted");
        assert_eq!((old, new), (None, None));
        tx.commit().await.expect("commit deletes");

        let _ = uuid_param(row_id);
    });
}

#[test]
fn prefix_seeked_lookup_and_unique_checks_avoid_linear_scans() {
    block_on(async {
        let kernel = CountingKernel::default();
        let engine = Engine::new(kernel.clone(), AutomergeRowCodec::new());
        engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, code TEXT, grp TEXT); \
                 CREATE UNIQUE INDEX idx_code ON items (code); \
                 CREATE INDEX idx_grp ON items (grp)",
                &SqlTranslator,
            )
            .await
            .expect("create schema");
        kernel.reset();
        let values = (0..200)
            .map(|i| format!("('code-{i:04}', 'grp-{}')", i % 10))
            .collect::<Vec<_>>()
            .join(", ");
        engine
            .translate_and_execute(
                &format!("INSERT INTO items (code, grp) VALUES {values}"),
                &SqlTranslator,
            )
            .await
            .expect("seed 200 rows");
        assert_eq!(kernel.scan_range_count("idx_code"), 200);
        assert_eq!(kernel.scan_range_count("items"), 200);
        assert!(
            !kernel
                .counts
                .lock()
                .expect("counts lock")
                .get_bytes
                .contains_key("items")
        );

        kernel.reset();
        let found_unique = engine
            .index_lookup("idx_code", &Row::new(vec![Value::from("code-0123")]))
            .await
            .expect("unique lookup")
            .expect("row exists");
        assert_eq!(found_unique.values[1], Value::from("code-0123"));
        assert_eq!(kernel.scan_bytes_count("idx_code"), 0);
        assert_eq!(kernel.scan_bytes_count("items"), 0);
        assert_eq!(kernel.scan_range_count("idx_code"), 1);

        kernel.reset();
        let found_grp = engine
            .index_lookup("idx_grp", &Row::new(vec![Value::from("grp-3")]))
            .await
            .expect("non-unique lookup")
            .expect("grp row exists");
        assert_eq!(found_grp.values[2], Value::from("grp-3"));
        assert_eq!(kernel.scan_bytes_count("idx_grp"), 0);
        assert_eq!(kernel.scan_bytes_count("items"), 0);
        assert_eq!(kernel.scan_range_count("idx_grp"), 1);

        kernel.reset();
        engine
            .translate_and_execute(
                "INSERT INTO items (code, grp) VALUES ('code-0200', 'grp-0')",
                &SqlTranslator,
            )
            .await
            .expect("insert 1 row");
        assert_eq!(kernel.scan_bytes_count("items"), 0);
        assert_eq!(kernel.scan_bytes_count("idx_code"), 0);
        assert_eq!(kernel.scan_bytes_count("idx_grp"), 0);
    });
}

#[test]
fn tombstoned_unique_claims_live_in_index_btree_and_block_older_uuids() {
    block_on(async {
        let kernel = CountingKernel::default();
        let engine = Engine::with_timestamp_provider(
            kernel.clone(),
            AutomergeRowCodec::new(),
            fixed_timestamp,
        );
        engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, code TEXT, grp TEXT); \
                 CREATE UNIQUE INDEX idx_code ON items (code); \
                 CREATE INDEX idx_grp ON items (grp)",
                &SqlTranslator,
            )
            .await
            .expect("create schema");

        let inserted = engine
            .translate_and_execute(
                "INSERT INTO items (code, grp) VALUES ('alpha', 'g1') RETURNING id",
                &SqlTranslator,
            )
            .await
            .expect("insert alpha");
        let u1 = *inserted[0].rows[0].values[0].as_uuid().expect("u1");

        engine
            .translate_and_execute_with_params(
                "DELETE FROM items WHERE id = $1",
                Some(&uuid_param(u1)),
                &SqlTranslator,
            )
            .await
            .expect("delete alpha");

        let rtx = kernel.read_transaction().await.expect("inspect indexes");
        let unique_entries = {
            let s = rtx.scan_entries("idx_code");
            pin_mut!(s);
            let mut out = Vec::new();
            while let Some(entry) = s.next().await {
                out.push(entry.expect("unique entry"));
            }
            out
        };
        assert_eq!(
            unique_entries,
            vec![(
                Row::new(vec![Value::from("alpha"), Value::Uuid(u1)]),
                Row::new(vec![Value::Bool(true)])
            )]
        );
        let grp_entries = {
            let s = rtx.scan_entries("idx_grp");
            pin_mut!(s);
            let mut out = Vec::new();
            while let Some(entry) = s.next().await {
                out.push(entry.expect("grp entry"));
            }
            out
        };
        assert_eq!(grp_entries, [] as [(Row, Row); 0]);
        drop(rtx);

        assert_eq!(
            engine
                .index_lookup("idx_code", &Row::new(vec![Value::from("alpha")]))
                .await
                .expect("lookup deleted alpha"),
            None
        );

        let older_engine =
            Engine::with_timestamp_provider(kernel.clone(), AutomergeRowCodec::new(), || {
                fixed_uuid(1_600_000_000)
            });
        kernel.reset();
        let err = older_engine
            .translate_and_execute(
                "INSERT INTO items (code, grp) VALUES ('alpha', 'g0')",
                &SqlTranslator,
            )
            .await
            .expect_err("older UUID cannot reclaim tombstoned unique key");
        assert!(
            matches!(err, EngineError::InvalidQuery("Unique index violation")),
            "unexpected error: {err:?}"
        );
        assert_eq!(kernel.scan_bytes_count("items"), 0);

        let reinserted = engine
            .translate_and_execute(
                "INSERT INTO items (code, grp) VALUES ('alpha', 'g2') RETURNING id",
                &SqlTranslator,
            )
            .await
            .expect("newer UUID can reclaim tombstoned unique key");
        let u2 = *reinserted[0].rows[0].values[0].as_uuid().expect("u2");
        assert!(u2 > u1);
        let found = engine
            .index_lookup("idx_code", &Row::new(vec![Value::from("alpha")]))
            .await
            .expect("lookup reinserted alpha")
            .expect("u2 row found");
        assert_eq!(found.values[0], Value::Uuid(u2));
    });
}

#[test]
fn rebuild_table_uses_single_pass_and_handles_tombstoned_unique_claims() {
    block_on(async {
        let kernel = CountingKernel::default();
        let engine = Engine::with_timestamp_provider(
            kernel.clone(),
            AutomergeRowCodec::new(),
            fixed_timestamp,
        );
        engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, code TEXT)",
                &SqlTranslator,
            )
            .await
            .expect("create table");
        let mut ids = Vec::new();
        for i in 0..10 {
            let res = engine
                .translate_and_execute(
                    &format!("INSERT INTO items (code) VALUES ('del-{i:02}') RETURNING id"),
                    &SqlTranslator,
                )
                .await
                .expect("insert to delete");
            ids.push(*res[0].rows[0].values[0].as_uuid().expect("id"));
        }
        for id in &ids {
            engine
                .translate_and_execute_with_params(
                    "DELETE FROM items WHERE id = $1",
                    Some(&uuid_param(*id)),
                    &SqlTranslator,
                )
                .await
                .expect("delete");
        }
        let values = (0..50)
            .map(|i| {
                if i == 0 {
                    "('del-00')".to_owned()
                } else {
                    format!("('live-{i:02}')")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        engine
            .translate_and_execute(
                &format!("INSERT INTO items (code) VALUES {values}"),
                &SqlTranslator,
            )
            .await
            .expect("seed 50 live rows");

        kernel.reset();
        engine
            .translate_and_execute(
                "CREATE UNIQUE INDEX idx_code ON items (code)",
                &SqlTranslator,
            )
            .await
            .expect("build unique index over live + older tombstone");
        assert_eq!(kernel.scan_bytes_count("items"), 1);

        let found = engine
            .index_lookup("idx_code", &Row::new(vec![Value::from("del-00")]))
            .await
            .expect("lookup live del-00")
            .expect("live row wins over older tombstone");
        assert!(*found.values[0].as_uuid().expect("winner id") > ids[0]);

        let dup_kernel = CountingKernel::default();
        let dup_engine = Engine::with_timestamp_provider(
            dup_kernel.clone(),
            AutomergeRowCodec::new(),
            fixed_timestamp,
        );
        dup_engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, code TEXT); \
                 INSERT INTO items (code) VALUES ('dup'), ('dup')",
                &SqlTranslator,
            )
            .await
            .expect("seed live collision");
        let err = dup_engine
            .translate_and_execute(
                "CREATE UNIQUE INDEX idx_code ON items (code)",
                &SqlTranslator,
            )
            .await
            .expect_err("live duplicate fails unique index creation");
        assert!(matches!(
            err,
            EngineError::InvalidQuery("Unique index violation")
        ));

        let stale_kernel = CountingKernel::default();
        let old_engine =
            Engine::with_timestamp_provider(stale_kernel.clone(), AutomergeRowCodec::new(), || {
                fixed_uuid(1_600_000_010)
            });
        let new_engine =
            Engine::with_timestamp_provider(stale_kernel.clone(), AutomergeRowCodec::new(), || {
                fixed_uuid(1_800_000_010)
            });
        old_engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, code TEXT); \
                 INSERT INTO items (code) VALUES ('taken')",
                &SqlTranslator,
            )
            .await
            .expect("insert older live row");
        let newer = new_engine
            .translate_and_execute(
                "INSERT INTO items (code) VALUES ('taken') RETURNING id",
                &SqlTranslator,
            )
            .await
            .expect("insert newer row");
        let newer_id = *newer[0].rows[0].values[0].as_uuid().expect("newer id");
        new_engine
            .translate_and_execute_with_params(
                "DELETE FROM items WHERE id = $1",
                Some(&uuid_param(newer_id)),
                &SqlTranslator,
            )
            .await
            .expect("delete newer row");
        let err = new_engine
            .translate_and_execute(
                "CREATE UNIQUE INDEX idx_code ON items (code)",
                &SqlTranslator,
            )
            .await
            .expect_err("newer tombstone blocks older live row");
        assert!(matches!(
            err,
            EngineError::InvalidQuery("Unique index violation")
        ));
    });
}

#[test]
fn mutate_transaction_and_mutate_rows_update_indexes_without_rebuild() {
    block_on(async {
        let kernel = CountingKernel::default();
        let engine = Engine::new(kernel.clone(), AutomergeRowCodec::new());
        engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, code TEXT, grp TEXT); \
                 CREATE UNIQUE INDEX idx_code ON items (code); \
                 CREATE INDEX idx_grp ON items (grp)",
                &SqlTranslator,
            )
            .await
            .expect("create schema");
        let inserted = engine
            .translate_and_execute(
                "INSERT INTO items (code, grp) VALUES ('c1', 'g1'), ('c2', 'g2') RETURNING id",
                &SqlTranslator,
            )
            .await
            .expect("seed two rows");
        let id1 = *inserted[0].rows[0].values[0].as_uuid().expect("id1");
        let id2 = *inserted[0].rows[1].values[0].as_uuid().expect("id2");

        kernel.reset();
        engine
            .mutate_transaction("items", id1, |codec, tx, _| {
                Box::pin(async move {
                    let row = Row::new(vec![
                        Value::Uuid(id1),
                        Value::from("c1-u"),
                        Value::from("g1-u"),
                    ]);
                    let (_, new, _) = codec
                        .mutate_row(tx, "items", id1, &row, &[1, 2], MutationMode::Write, None)
                        .await?;
                    Ok(((), new))
                })
            })
            .await
            .expect("mutate_transaction");
        assert_eq!(kernel.scan_bytes_count("items"), 0);
        assert_eq!(kernel.scan_bytes_count("idx_code"), 0);
        assert_eq!(kernel.scan_bytes_count("idx_grp"), 0);
        assert_eq!(
            engine
                .index_lookup("idx_code", &Row::new(vec![Value::from("c1")]))
                .await
                .expect("old code gone"),
            None
        );
        assert_eq!(
            engine
                .index_lookup("idx_code", &Row::new(vec![Value::from("c1-u")]))
                .await
                .expect("new code found")
                .expect("row")
                .values[0],
            Value::Uuid(id1)
        );

        kernel.reset();
        engine
            .mutate_rows(&[(String::from("items"), id2)], |codec, tx| {
                Box::pin(async move {
                    let row = Row::new(vec![
                        Value::Uuid(id2),
                        Value::from("c2-u"),
                        Value::from("g2-u"),
                    ]);
                    let (old, new, _) = codec
                        .mutate_row(tx, "items", id2, &row, &[1, 2], MutationMode::Write, None)
                        .await?;
                    Ok((
                        (),
                        vec![RowMutation {
                            table: String::from("items"),
                            row: id2,
                            old,
                            new,
                        }],
                    ))
                })
            })
            .await
            .expect("mutate_rows");
        assert_eq!(kernel.scan_bytes_count("items"), 0);
        assert_eq!(kernel.scan_bytes_count("idx_code"), 0);
        assert_eq!(kernel.scan_bytes_count("idx_grp"), 0);
        assert_eq!(
            engine
                .index_lookup("idx_grp", &Row::new(vec![Value::from("g2-u")]))
                .await
                .expect("new grp found")
                .expect("row")
                .values[0],
            Value::Uuid(id2)
        );
    });
}

#[test]
fn sync_unique_collision_tombstones_loser_and_removes_all_loser_indexes() {
    block_on(async {
        let u1 = Uuid::parse_str("018f0f8e-7b6d-7c4a-8f12-000000000001").expect("u1");
        let u2 = Uuid::parse_str("018f0f8e-7b6d-7c4a-8f12-000000000002").expect("u2");
        let u3 = Uuid::parse_str("018f0f8e-7b6d-7c4a-8f12-000000000003").expect("u3");

        let make_peer = || async {
            let kernel = CountingKernel::default();
            let engine = Engine::new(kernel.clone(), AutomergeRowCodec::new());
            engine
                .translate_and_execute(
                    "CREATE TABLE items (id UUID PRIMARY KEY, email TEXT, tag TEXT); \
                     CREATE UNIQUE INDEX idx_email ON items (email); \
                     CREATE INDEX idx_tag ON items (tag)",
                    &SqlTranslator,
                )
                .await
                .expect("schema");
            (kernel, engine)
        };
        let encode_row = |codec: &AutomergeRowCodec, c1: &str, c2: &str, row: Row| {
            let mut doc = AutoCommit::new().with_actor(codec.next_actor());
            let id = *row.values[0].as_uuid().expect("uuid");
            let v1 = row.values[1].as_text().expect("v1");
            let v2 = row.values[2].as_text().expect("v2");
            let layout = vec![
                (String::from("id"), Value::Null),
                (String::from(c1), Value::Null),
                (String::from(c2), Value::Null),
            ];
            doc.put(
                ROOT,
                "\0engine_columns",
                ScalarValue::Bytes(postcard::to_allocvec(&layout).expect("layout")),
            )
            .expect("columns");
            doc.put(
                ROOT,
                "id",
                ScalarValue::Bytes(postcard::to_allocvec(&Value::Uuid(id)).expect("id")),
            )
            .expect("id");
            doc.put(
                ROOT,
                c1,
                ScalarValue::Bytes(postcard::to_allocvec(&Value::from(v1)).expect("v1")),
            )
            .expect("v1");
            doc.put(
                ROOT,
                c2,
                ScalarValue::Bytes(postcard::to_allocvec(&Value::from(v2)).expect("v2")),
            )
            .expect("v2");
            doc.save()
        };

        let codec = AutomergeRowCodec::new();
        let s1 = encode_row(
            &codec,
            "email",
            "tag",
            Row::new(vec![
                Value::Uuid(u1),
                Value::from("dup@x"),
                Value::from("t1"),
            ]),
        );
        let s2 = encode_row(
            &codec,
            "email",
            "tag",
            Row::new(vec![
                Value::Uuid(u2),
                Value::from("dup@x"),
                Value::from("t2"),
            ]),
        );

        for order in [
            [(u1, s1.clone()), (u2, s2.clone())],
            [(u2, s2.clone()), (u1, s1.clone())],
        ] {
            let (kernel, engine) = make_peer().await;
            for (id, state) in order {
                kernel.reset();
                engine
                    .mutate_tables_with_commit(
                        &[String::from("items")],
                        |codec, tx| {
                            Box::pin(async move {
                                let (old, new) = codec.merge_state(tx, "items", id, &state).await?;
                                let mut summary = MutationSummary::default();
                                summary.record_row(RowMutation {
                                    table: String::from("items"),
                                    row: id,
                                    old,
                                    new,
                                });
                                Ok(((), summary))
                            })
                        },
                        |()| Ok(()),
                        WriteTransaction::commit,
                    )
                    .await
                    .expect("merge competing row");
                assert_eq!(kernel.scan_bytes_count("items"), 0);
            }
            let rtx = kernel.read_transaction().await.expect("check state");
            assert!(
                codec
                    .row_is_deleted(&rtx, "items", &u1)
                    .await
                    .expect("deleted")
            );
            assert!(
                codec
                    .get_row(&rtx, "items", &u1)
                    .await
                    .expect("get u1")
                    .is_none()
            );
            drop(rtx);
            assert_eq!(
                engine
                    .index_lookup("idx_email", &Row::new(vec![Value::from("dup@x")]))
                    .await
                    .expect("email winner")
                    .expect("u2 live")
                    .values[0],
                Value::Uuid(u2)
            );
            assert_eq!(
                engine
                    .index_lookup("idx_tag", &Row::new(vec![Value::from("t1")]))
                    .await
                    .expect("loser tag cleared"),
                None
            );
            assert_eq!(
                engine
                    .index_lookup("idx_tag", &Row::new(vec![Value::from("t2")]))
                    .await
                    .expect("winner tag kept")
                    .expect("u2 tag")
                    .values[0],
                Value::Uuid(u2)
            );
        }

        // Tombstone u2 > u1 arriving onto live u1 tombstones u1 and clears its indexes.
        let (kernel, engine) = make_peer().await;
        engine
            .mutate_tables_with_commit(
                &[String::from("items")],
                |codec, tx| {
                    let s1 = s1.clone();
                    Box::pin(async move {
                        let (old, new) = codec.merge_state(tx, "items", u1, &s1).await?;
                        let mut summary = MutationSummary::default();
                        summary.record_row(RowMutation {
                            table: String::from("items"),
                            row: u1,
                            old,
                            new,
                        });
                        Ok(((), summary))
                    })
                },
                |()| Ok(()),
                WriteTransaction::commit,
            )
            .await
            .expect("apply u1");
        let (tomb_meta, _tomb_state) = {
            let tmp_kernel = InMemoryKernel::new();
            let tmp_engine = Engine::new(tmp_kernel.clone(), AutomergeRowCodec::new());
            tmp_engine
                .translate_and_execute(
                    "CREATE TABLE items (id UUID PRIMARY KEY, email TEXT, tag TEXT)",
                    &SqlTranslator,
                )
                .await
                .expect("tmp schema");
            let mut wtx = tmp_kernel.write_transaction().await.expect("tmp wtx");
            codec
                .merge_state(&mut wtx, "items", u2, &s2)
                .await
                .expect("tmp seed u2");
            codec
                .delete_row(&mut wtx, "items", &u2)
                .await
                .expect("tmp delete u2");
            wtx.commit().await.expect("tmp commit");
            let rtx = tmp_kernel.read_transaction().await.expect("tmp rtx");
            (
                codec
                    .export_metadata(&rtx, "items", u2)
                    .await
                    .expect("meta"),
                codec
                    .export_state(&rtx, "items", u2, usize::MAX)
                    .await
                    .expect("state"),
            )
        };
        engine
            .mutate_tables_with_commit(
                &[String::from("items")],
                |codec, tx| {
                    let tomb_meta = tomb_meta.clone();
                    Box::pin(async move {
                        codec.merge_metadata(tx, "items", u2, &tomb_meta).await?;
                        let mut summary = MutationSummary::default();
                        summary.record_row(RowMutation {
                            table: String::from("items"),
                            row: u2,
                            old: None,
                            new: None,
                        });
                        Ok(((), summary))
                    })
                },
                |()| Ok(()),
                WriteTransaction::commit,
            )
            .await
            .expect("apply tombstone u2");
        let rtx = kernel
            .read_transaction()
            .await
            .expect("check u1 tombstoned");
        assert!(
            codec
                .row_is_deleted(&rtx, "items", &u1)
                .await
                .expect("u1 deleted")
        );
        drop(rtx);
        assert_eq!(
            engine
                .index_lookup("idx_email", &Row::new(vec![Value::from("dup@x")]))
                .await
                .expect("email empty"),
            None
        );
        assert_eq!(
            engine
                .index_lookup("idx_tag", &Row::new(vec![Value::from("t1")]))
                .await
                .expect("u1 tag cleared"),
            None
        );

        // Cross-index collision: u1(a=1,b=1), u2(a=1,b=2), u3(a=2,b=2) -> u3 wins in all orders.
        let cross_rows = [
            (
                u1,
                encode_row(
                    &codec,
                    "a",
                    "b",
                    Row::new(vec![Value::Uuid(u1), Value::from("a1"), Value::from("b1")]),
                ),
            ),
            (
                u2,
                encode_row(
                    &codec,
                    "a",
                    "b",
                    Row::new(vec![Value::Uuid(u2), Value::from("a1"), Value::from("b2")]),
                ),
            ),
            (
                u3,
                encode_row(
                    &codec,
                    "a",
                    "b",
                    Row::new(vec![Value::Uuid(u3), Value::from("a2"), Value::from("b2")]),
                ),
            ),
        ];
        for perm in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let kernel = CountingKernel::default();
            let engine = Engine::new(kernel.clone(), AutomergeRowCodec::new());
            engine
                .translate_and_execute(
                    "CREATE TABLE items (id UUID PRIMARY KEY, a TEXT, b TEXT); \
                     CREATE UNIQUE INDEX idx_a ON items (a); \
                     CREATE UNIQUE INDEX idx_b ON items (b)",
                    &SqlTranslator,
                )
                .await
                .expect("cross schema");
            for idx in perm {
                let (id, state) = cross_rows[idx].clone();
                engine
                    .mutate_tables_with_commit(
                        &[String::from("items")],
                        |codec, tx| {
                            Box::pin(async move {
                                let (old, new) = codec.merge_state(tx, "items", id, &state).await?;
                                let mut summary = MutationSummary::default();
                                summary.record_row(RowMutation {
                                    table: String::from("items"),
                                    row: id,
                                    old,
                                    new,
                                });
                                Ok(((), summary))
                            })
                        },
                        |()| Ok(()),
                        WriteTransaction::commit,
                    )
                    .await
                    .expect("apply cross row");
            }
            let rtx = kernel.read_transaction().await.expect("check cross");
            assert!(codec.row_is_deleted(&rtx, "items", &u1).await.expect("u1"));
            assert!(codec.row_is_deleted(&rtx, "items", &u2).await.expect("u2"));
            assert!(!codec.row_is_deleted(&rtx, "items", &u3).await.expect("u3"));
            drop(rtx);
        }
    });
}

#[test]
fn ten_thousand_row_indexed_table_reconstructs_and_reindexes_only_one_row() {
    block_on(async {
        let kernel = CountingKernel::default();
        let engine = Engine::new(kernel.clone(), AutomergeRowCodec::new());
        engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, code TEXT, group_name TEXT, body TEXT); \
                 CREATE UNIQUE INDEX idx_code ON items (code); \
                 CREATE INDEX idx_group ON items (group_name)",
                &SqlTranslator,
            )
            .await
            .expect("create 10k schema");

        let mut target_id = Uuid::nil();
        for chunk in 0..20 {
            let start = chunk * 500;
            let values = (start..start + 500)
                .map(|i| format!("('code-{i:05}', 'grp-{:02}', 'body-{i:05}')", i % 20))
                .collect::<Vec<_>>()
                .join(", ");
            let res = engine
                .translate_and_execute(
                    &format!(
                        "INSERT INTO items (code, group_name, body) VALUES {values} RETURNING id"
                    ),
                    &SqlTranslator,
                )
                .await
                .expect("seed 500 rows");
            if chunk == 10 {
                target_id = *res[0].rows[0].values[0].as_uuid().expect("target id");
            }
        }

        let target_state = engine
            .read_transaction(|codec, rtx| {
                Box::pin(async move {
                    codec
                        .export_state(rtx, "items", target_id, usize::MAX)
                        .await
                })
            })
            .await
            .expect("export target")
            .expect("target state");
        let mut doc = AutoCommit::load(&target_state).expect("load target");
        let codec = AutomergeRowCodec::new();
        doc.set_actor(codec.next_actor());
        let heads = doc.get_heads();
        doc.put(
            ROOT,
            "code",
            ScalarValue::Bytes(postcard::to_allocvec(&Value::from("code-99999")).expect("code")),
        )
        .expect("put code");
        doc.put(
            ROOT,
            "group_name",
            ScalarValue::Bytes(postcard::to_allocvec(&Value::from("grp-99")).expect("grp")),
        )
        .expect("put grp");
        doc.put(
            ROOT,
            "body",
            ScalarValue::Bytes(postcard::to_allocvec(&Value::from("updated")).expect("body")),
        )
        .expect("put body");
        let delta = doc.save_after(&heads);
        let change_id = DocumentChangeId(
            automerge::Change::from_bytes(delta.clone())
                .expect("change")
                .hash()
                .0
                .to_vec(),
        );

        kernel.reset();
        engine
            .apply_inbound_change("items", target_id, &change_id, &delta)
            .await
            .expect("apply single synced change");

        assert_eq!(kernel.scan_bytes_count("items"), 0);
        assert_eq!(kernel.scan_bytes_count("idx_code"), 0);
        assert_eq!(kernel.scan_bytes_count("idx_group"), 0);
        assert_eq!(kernel.scan_range_count("items"), 1);
        assert!(kernel.put_bytes_count("idx_code") <= 2);
        assert!(kernel.remove_bytes_count("idx_code") <= 1);
        assert!(kernel.put_bytes_count("idx_group") <= 2);
        assert!(kernel.remove_bytes_count("idx_group") <= 1);

        assert_eq!(
            engine
                .index_lookup("idx_code", &Row::new(vec![Value::from("code-05000")]))
                .await
                .expect("old code absent"),
            None
        );
        assert_eq!(
            engine
                .index_lookup("idx_code", &Row::new(vec![Value::from("code-99999")]))
                .await
                .expect("new code found")
                .expect("row")
                .values[0],
            Value::Uuid(target_id)
        );
        assert_eq!(
            engine
                .index_lookup("idx_group", &Row::new(vec![Value::from("grp-99")]))
                .await
                .expect("new group found")
                .expect("row")
                .values[0],
            Value::Uuid(target_id)
        );
    });
}
