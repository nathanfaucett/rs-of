use std::{
    collections::BTreeSet,
    ops::Bound,
    sync::atomic::{AtomicUsize, Ordering},
};

use engine::{
    DocumentDigest, Engine, EngineResult, ExportedDelta, InMemoryKernel, Kernel, ReadTransaction,
    RowCodec, RowReconciler, WriteTransaction,
};
use engine_automerge::AutomergeRowCodec;
use futures::{Stream, executor::block_on};
use sql_translator::SqlTranslator;
use value::Value;

struct CountingReadTx<T> {
    inner: T,
    chunk_values_read: AtomicUsize,
}

impl<T: ReadTransaction> ReadTransaction for CountingReadTx<T> {
    async fn get_bytes(&self, table: &str, key: &[u8]) -> EngineResult<Option<Vec<u8>>> {
        if let Ok(parsed) = btree_automerge::DocumentChangeKey::decode_ordered(key)
            && !parsed.r#type().is_summary()
        {
            self.chunk_values_read.fetch_add(1, Ordering::Relaxed);
        }
        self.inner.get_bytes(table, key).await
    }

    fn scan_bytes<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + Send + 'a {
        self.inner.scan_bytes(table)
    }

    fn scan_bytes_range<'a>(
        &'a self,
        table: &'a str,
        range: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> impl Stream<Item = EngineResult<(Vec<u8>, Vec<u8>)>> + Send + 'a {
        self.inner.scan_bytes_range(table, range)
    }
}

#[test]
fn row_sync_summaries_page_ascending_and_point_get_avoids_chunk_reads() {
    block_on(async {
        let translator = SqlTranslator;
        let engine = Engine::new(InMemoryKernel::new(), AutomergeRowCodec::new());
        engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, body TEXT NOT NULL)",
                &translator,
            )
            .await
            .expect("create items");
        let mut ids = Vec::new();
        for index in 0..10 {
            let res = engine
                .translate_and_execute(
                    &format!("INSERT INTO items (body) VALUES ('v{index}') RETURNING id"),
                    &translator,
                )
                .await
                .expect("insert item");
            let Value::Uuid(id) = res[0].rows[0].values[0] else {
                panic!("expected UUID");
            };
            ids.push(id);
        }
        ids.sort();

        let tx = engine.kernel().read_transaction().await.expect("read tx");
        let wrapped = CountingReadTx {
            inner: tx,
            chunk_values_read: AtomicUsize::new(0),
        };
        let page1 = engine
            .reconciler()
            .row_sync_summaries(&wrapped, "items", None, Some(4))
            .await
            .expect("page 1");
        assert_eq!(page1.len(), 4);
        assert_eq!(
            page1.iter().map(|s| s.row).collect::<Vec<_>>(),
            ids[..4].to_vec()
        );
        let page2 = engine
            .reconciler()
            .row_sync_summaries(&wrapped, "items", Some(page1[3].row), Some(4))
            .await
            .expect("page 2");
        assert_eq!(
            page2.iter().map(|s| s.row).collect::<Vec<_>>(),
            ids[4..8].to_vec()
        );
        let page3 = engine
            .reconciler()
            .row_sync_summaries(&wrapped, "items", Some(page2[3].row), Some(4))
            .await
            .expect("page 3");
        assert_eq!(
            page3.iter().map(|s| s.row).collect::<Vec<_>>(),
            ids[8..].to_vec()
        );
        let single = engine
            .reconciler()
            .row_sync_summary(&wrapped, "items", ids[5])
            .await
            .expect("single summary")
            .expect("row exists");
        assert_eq!(single, page2[1]);
        assert_eq!(single.heads.len(), 1);
        assert_eq!(
            single.digest,
            DocumentDigest::from_heads_and_metadata(&single.heads, &[])
        );
        assert_eq!(wrapped.chunk_values_read.load(Ordering::Relaxed), 0);
    });
}

#[test]
#[allow(
    clippy::too_many_lines,
    clippy::large_futures,
    reason = "end-to-end reconciler test exercises fast-path and diverged ancestor delta convergence"
)]
fn export_delta_after_and_ancestor_negotiation_converge_without_full_history() {
    block_on(async {
        let translator = SqlTranslator;
        let peer_a = Engine::new(InMemoryKernel::new(), AutomergeRowCodec::new());
        let peer_b = Engine::new(InMemoryKernel::new(), AutomergeRowCodec::new());
        let ddl =
            "CREATE TABLE notes (id UUID PRIMARY KEY, body TEXT NOT NULL, rev INTEGER NOT NULL)";
        peer_a
            .translate_and_execute(ddl, &translator)
            .await
            .expect("ddl a");
        peer_b
            .translate_and_execute(ddl, &translator)
            .await
            .expect("ddl b");

        let inserted = peer_a
            .translate_and_execute(
                "INSERT INTO notes (body, rev) VALUES ('seed', 0) RETURNING id",
                &translator,
            )
            .await
            .expect("seed a");
        let Value::Uuid(row_id) = inserted[0].rows[0].values[0] else {
            panic!("expected UUID");
        };

        let tx_a = peer_a.kernel().read_transaction().await.expect("read a");
        let seed_state = peer_a
            .reconciler()
            .export_state(&tx_a, "notes", row_id, usize::MAX)
            .await
            .expect("export seed")
            .expect("seed exists");
        drop(tx_a);
        let mut tx_b = peer_b.kernel().write_transaction().await.expect("write b");
        peer_b
            .reconciler()
            .ensure_table(&mut tx_b, "notes")
            .await
            .expect("ensure notes b");
        peer_b
            .reconciler()
            .merge_state(&mut tx_b, "notes", row_id, &seed_state)
            .await
            .expect("merge seed b");
        tx_b.commit().await.expect("commit seed b");

        for rev in 1..=300 {
            let sql = format!("UPDATE notes SET rev = {rev} WHERE id = CAST('{row_id}' AS UUID)");
            let results = peer_a
                .translate_and_execute(&sql, &translator)
                .await
                .expect("update a");
            assert_eq!(results.len(), 1);
        }
        let tx_a = peer_a.kernel().read_transaction().await.expect("read a");
        let tx_b = peer_b.kernel().read_transaction().await.expect("read b");
        let sum_b = peer_b
            .reconciler()
            .row_sync_summary(&tx_b, "notes", row_id)
            .await
            .expect("sum b")
            .expect("b exists");
        assert!(matches!(
            peer_a
                .reconciler()
                .export_delta_after(&tx_a, "notes", row_id, &[], usize::MAX)
                .await
                .expect("empty heads"),
            ExportedDelta::UseSnapshot
        ));
        let ExportedDelta::Changes(changes) = peer_a
            .reconciler()
            .export_delta_after(&tx_a, "notes", row_id, &sum_b.heads, usize::MAX)
            .await
            .expect("fast path delta")
        else {
            panic!("expected Changes");
        };
        assert_eq!(changes.len(), 300);
        drop(tx_a);
        drop(tx_b);

        let mut tx_b = peer_b.kernel().write_transaction().await.expect("write b");
        let refs: Vec<_> = changes
            .iter()
            .map(|(id, p)| (id.clone(), p.as_slice()))
            .collect();
        peer_b
            .reconciler()
            .apply_changes(&mut tx_b, "notes", row_id, &refs)
            .await
            .expect("apply fast path");
        tx_b.commit().await.expect("commit fast path");

        let tx_a = peer_a.kernel().read_transaction().await.expect("read a");
        let tx_b = peer_b.kernel().read_transaction().await.expect("read b");
        let sum_a = peer_a
            .reconciler()
            .row_sync_summary(&tx_a, "notes", row_id)
            .await
            .expect("sum a")
            .expect("a");
        let sum_b = peer_b
            .reconciler()
            .row_sync_summary(&tx_b, "notes", row_id)
            .await
            .expect("sum b")
            .expect("b");
        assert_eq!(sum_a.digest, sum_b.digest);
        let ExportedDelta::Changes(empty) = peer_a
            .reconciler()
            .export_delta_after(&tx_a, "notes", row_id, &sum_b.heads, usize::MAX)
            .await
            .expect("same heads")
        else {
            panic!("expected empty Changes");
        };
        assert_eq!(empty, []);
        drop(tx_a);
        drop(tx_b);

        for i in 1..=5 {
            peer_a
                .translate_and_execute(
                    &format!("UPDATE notes SET body = 'a-{i}' WHERE id = CAST('{row_id}' AS UUID)"),
                    &translator,
                )
                .await
                .expect("fork a");
        }
        for i in 1..=3 {
            peer_b
                .translate_and_execute(
                    &format!("UPDATE notes SET body = 'b-{i}' WHERE id = CAST('{row_id}' AS UUID)"),
                    &translator,
                )
                .await
                .expect("fork b");
        }

        let tx_a = peer_a.kernel().read_transaction().await.expect("read a");
        let tx_b = peer_b.kernel().read_transaction().await.expect("read b");
        let _sum_a = peer_a
            .reconciler()
            .row_sync_summary(&tx_a, "notes", row_id)
            .await
            .expect("sum a")
            .expect("a");
        let sum_b = peer_b
            .reconciler()
            .row_sync_summary(&tx_b, "notes", row_id)
            .await
            .expect("sum b")
            .expect("b");
        assert!(matches!(
            peer_a
                .reconciler()
                .export_delta_after(&tx_a, "notes", row_id, &sum_b.heads, usize::MAX)
                .await
                .expect("diverged a"),
            ExportedDelta::Diverged
        ));
        let anc_a = peer_a
            .reconciler()
            .head_ancestors(&tx_a, "notes", row_id, 64)
            .await
            .expect("ancestors a");
        let anc_b = peer_b
            .reconciler()
            .head_ancestors(&tx_b, "notes", row_id, 64)
            .await
            .expect("ancestors b");
        assert!(!anc_a.is_empty() && anc_a.len() <= 64);
        assert!(!anc_b.is_empty() && anc_b.len() <= 64);
        assert_eq!(anc_a.iter().collect::<BTreeSet<_>>().len(), anc_a.len());

        let ExportedDelta::Changes(delta_a_to_b) = peer_a
            .reconciler()
            .export_delta_from_ancestors(&tx_a, "notes", row_id, &anc_b, usize::MAX)
            .await
            .expect("delta a->b")
        else {
            panic!("expected Changes a->b");
        };
        let ExportedDelta::Changes(delta_b_to_a) = peer_b
            .reconciler()
            .export_delta_from_ancestors(&tx_b, "notes", row_id, &anc_a, usize::MAX)
            .await
            .expect("delta b->a")
        else {
            panic!("expected Changes b->a");
        };
        assert_eq!(delta_a_to_b.len(), 5);
        assert_eq!(delta_b_to_a.len(), 3);
        let disjoint = peer_a
            .reconciler()
            .export_delta_from_ancestors(&tx_a, "notes", row_id, &[[99u8; 32]], usize::MAX)
            .await
            .expect("disjoint");
        assert_eq!(disjoint, ExportedDelta::UseSnapshot);
        drop(tx_a);
        drop(tx_b);

        let mut tx_a = peer_a.kernel().write_transaction().await.expect("write a");
        let refs_b: Vec<_> = delta_b_to_a
            .iter()
            .map(|(id, p)| (id.clone(), p.as_slice()))
            .collect();
        peer_a
            .reconciler()
            .apply_changes(&mut tx_a, "notes", row_id, &refs_b)
            .await
            .expect("apply b->a");
        tx_a.commit().await.expect("commit a");
        let mut tx_b = peer_b.kernel().write_transaction().await.expect("write b");
        let refs_a: Vec<_> = delta_a_to_b
            .iter()
            .map(|(id, p)| (id.clone(), p.as_slice()))
            .collect();
        peer_b
            .reconciler()
            .apply_changes(&mut tx_b, "notes", row_id, &refs_a)
            .await
            .expect("apply a->b");
        tx_b.commit().await.expect("commit b");

        let tx_a = peer_a.kernel().read_transaction().await.expect("read a");
        let tx_b = peer_b.kernel().read_transaction().await.expect("read b");
        let final_a = peer_a
            .reconciler()
            .row_sync_summary(&tx_a, "notes", row_id)
            .await
            .expect("final a")
            .expect("a");
        let final_b = peer_b
            .reconciler()
            .row_sync_summary(&tx_b, "notes", row_id)
            .await
            .expect("final b")
            .expect("b");
        assert_eq!(final_a.digest, final_b.digest);
    });
}
