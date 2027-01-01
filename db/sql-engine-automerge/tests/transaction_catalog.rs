use core::future::pending;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use automerge::{AutoCommit, ROOT, transaction::Transactable};
use btree::BTreeTransaction;
use btree_automerge::{AutomergeBTreeTransaction, AutomergeChangeStore, ThresholdPolicy};
use engine::{
    ENGINE_TABLE_FIELDS_STORAGE, ENGINE_TABLES_STORAGE, Engine, EngineError, EngineResult,
    InMemoryKernel, Kernel, MutationMode, ReadTransaction, RowCatalog, RowCodec, WriteTransaction,
};
use engine_automerge::AutomergeRowCodec;
use futures::{FutureExt, Stream, executor::block_on};
use sql_translator::SqlTranslator;
use uuid::Uuid;
use value::{Row, Value};

#[derive(Default)]
struct Reads {
    tables: AtomicUsize,
    fields: AtomicUsize,
    conflicts: AtomicUsize,
    pause_ensure: AtomicBool,
    pause_merge: AtomicBool,
}

impl Reads {
    fn take(&self) -> (usize, usize, usize) {
        (
            self.tables.swap(0, Ordering::Relaxed),
            self.fields.swap(0, Ordering::Relaxed),
            self.conflicts.swap(0, Ordering::Relaxed),
        )
    }
}

struct CountingCodec {
    inner: AutomergeRowCodec,
    reads: Arc<Reads>,
}

macro_rules! delegate {
    ($($name:ident<$bound:ident>($($argument:ident: $argument_type:ty),*) -> $output:ty;)*) => {$(
        async fn $name<T: $bound>(&self, $($argument: $argument_type),*) -> EngineResult<$output> {
            self.inner.$name($($argument),*).await
        }
    )*};
}

impl RowCodec for CountingCodec {
    delegate! {
        drop_table<WriteTransaction>(transaction: &mut T, table: &str) -> ();
        get_row<ReadTransaction>(transaction: &T, table: &str, row: &Uuid) -> Option<Row>;
        put_row<WriteTransaction>(transaction: &mut T, table: &str, row: Uuid, value: Row) -> ();
        remove_row<WriteTransaction>(transaction: &mut T, table: &str, row: &Uuid) -> Option<Row>;
        encode_row<ReadTransaction>(transaction: &T, table: &str, row: &Uuid, value: &Row, columns: &[usize]) -> Vec<u8>;
        conflict_values<ReadTransaction>(transaction: &T, table: &str, row: &Uuid) -> Vec<(usize, Vec<Value>)>;
        encode_resolution<ReadTransaction>(transaction: &T, table: &str, row: &Uuid, value: &Row, columns: &[usize]) -> Vec<u8>;
        delete_row<WriteTransaction>(transaction: &mut T, table: &str, row: &Uuid) -> (Option<Row>, Option<Row>);
        row_is_deleted<ReadTransaction>(transaction: &T, table: &str, row: &Uuid) -> bool;
        row_has_dropped_definition<ReadTransaction>(transaction: &T, table: &str, row: &Uuid) -> bool;
        table_definition_was_dropped<ReadTransaction>(transaction: &T, row: &Uuid) -> bool;
        drop_table_definition<WriteTransaction>(transaction: &mut T, row: &Uuid, event: Uuid) -> ();
        table_drop_events<ReadTransaction>(transaction: &T, table: &str) -> Vec<Uuid>;
        set_observed_table_drops<WriteTransaction>(transaction: &mut T, row: &Uuid, events: Vec<Uuid>) -> ();
        observed_table_drops<ReadTransaction>(transaction: &T, row: &Uuid) -> Vec<Uuid>;
    }

    async fn ensure_table<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
    ) -> EngineResult<()> {
        self.inner.ensure_table(transaction, table).await?;
        if self.reads.pause_ensure.swap(false, Ordering::Relaxed) {
            pending::<()>().await;
        }
        Ok(())
    }

    async fn mutate_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        value: &Row,
        changed_columns: &[usize],
        mode: MutationMode,
        max_history_bytes: Option<usize>,
    ) -> EngineResult<(Option<Row>, Option<Row>, Vec<u8>)> {
        let result = self
            .inner
            .mutate_row(
                transaction,
                table,
                row,
                value,
                changed_columns,
                mode,
                max_history_bytes,
            )
            .await?;
        if table == "items" && self.reads.pause_merge.swap(false, Ordering::Relaxed) {
            pending::<()>().await;
        }
        Ok(result)
    }

    async fn merge_row<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        value: &[u8],
    ) -> EngineResult<(Option<Row>, Option<Row>)> {
        let result = self.inner.merge_row(transaction, table, row, value).await?;
        if table == "items" && self.reads.pause_merge.swap(false, Ordering::Relaxed) {
            pending::<()>().await;
        }
        Ok(result)
    }

    async fn conflicted_columns<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: &Uuid,
        table_rows: &[(Uuid, Row)],
        table_fields: &[(Uuid, Row)],
    ) -> EngineResult<Vec<usize>> {
        self.reads.conflicts.fetch_add(1, Ordering::Relaxed);
        self.inner
            .conflicted_columns(transaction, table, row, table_rows, table_fields)
            .await
    }

    fn scan_rows<'a, T: ReadTransaction>(
        &'a self,
        transaction: &'a T,
        table: &'a str,
        catalog: Option<RowCatalog<'a>>,
    ) -> impl Stream<Item = EngineResult<(Uuid, Row)>> + Send + 'a {
        self.inner.scan_rows(transaction, table, catalog)
    }

    fn scan_row_states<'a, T: ReadTransaction>(
        &'a self,
        transaction: &'a T,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Uuid, Row, bool)>> + Send + 'a {
        match table {
            ENGINE_TABLES_STORAGE => {
                self.reads.tables.fetch_add(1, Ordering::Relaxed);
            }
            ENGINE_TABLE_FIELDS_STORAGE => {
                self.reads.fields.fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }
        self.inner.scan_row_states(transaction, table)
    }
}

fn id(value: u64) -> Uuid {
    Uuid::parse_str(&format!("018f0f8e-7b6d-7c4a-8f12-{value:012x}"))
        .expect("fixed UUIDv7 identity")
}

async fn fixture() -> (
    Engine<InMemoryKernel, CountingCodec>,
    InMemoryKernel,
    Arc<Reads>,
    [Uuid; 2],
) {
    let kernel = InMemoryKernel::new();
    let reads = Arc::new(Reads::default());
    let engine = Engine::new(
        kernel.clone(),
        CountingCodec {
            inner: AutomergeRowCodec::new(),
            reads: Arc::clone(&reads),
        },
    );
    let inserted = engine
        .translate_and_execute(
            "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT); \
         CREATE TABLE other (id UUID PRIMARY KEY, label TEXT); \
         INSERT INTO items (label) VALUES ('base') RETURNING id; \
         INSERT INTO other (label) VALUES ('base') RETURNING id",
            &SqlTranslator,
        )
        .await
        .expect("two real rows");
    let ids = [2, 3].map(|index| {
        *inserted[index].rows[0].values[0]
            .as_uuid()
            .expect("generated key")
    });
    let left = AutomergeRowCodec::new();
    let right = AutomergeRowCodec::new();
    let mut transaction = kernel.write_transaction().await.expect("conflict fixture");
    for (table, key) in [("items", ids[0]), ("other", ids[1])] {
        let a = left
            .encode_row(
                &transaction,
                table,
                &key,
                &Row::new(vec![Value::Uuid(key), Value::from("left")]),
                &[1],
            )
            .await
            .expect("left branch");
        let b = right
            .encode_row(
                &transaction,
                table,
                &key,
                &Row::new(vec![Value::Uuid(key), Value::from("right")]),
                &[1],
            )
            .await
            .expect("right branch");
        for change in [a, b] {
            Box::pin(left.merge_row(&mut transaction, table, key, &change))
                .await
                .expect("merge real conflict");
        }
    }
    transaction.commit().await.expect("commit conflicts");
    reads.take();
    (engine, kernel, reads, ids)
}

#[test]
#[allow(
    clippy::large_futures,
    reason = "sequential integration test operations"
)]
fn select_conflict_select_conflict_reuses_one_transaction_catalog_but_inspects_both_rows() {
    block_on(async {
        let (engine, _, reads, ids) = fixture().await;
        let mut transaction = engine.transaction().await.expect("one immutable snapshot");
        for (table, key) in [("items", ids[0]), ("other", ids[1])] {
            let results = transaction
                .translate_and_execute(&format!("SELECT id FROM {table}"), &SqlTranslator)
                .await
                .expect("SELECT before conflict inspection");
            assert_eq!(results[0].rows, vec![Row::new(vec![Value::Uuid(key)])]);
            assert_eq!(
                transaction
                    .row_conflicts(table, &Row::new(vec![Value::Uuid(key)]))
                    .await
                    .expect("real concurrent conflict"),
                vec!["label"]
            );
        }
        assert_eq!(
            reads.take(),
            (1, 1, 2),
            "one table/field traversal pair, two actual conflict inspections"
        );
        transaction
            .rollback()
            .await
            .expect("finish read transaction");
    });
}

fn key(id: Uuid) -> Row {
    Row::new(vec![Value::Uuid(id)])
}

#[test]
#[allow(
    clippy::large_futures,
    reason = "sequential integration test operations"
)]
fn conflict_first_initializes_catalog_and_every_call_inspects_current_snapshot() {
    block_on(async {
        let (engine, _, reads, ids) = fixture().await;
        for _ in 0..2 {
            let mut transaction = engine.transaction().await.expect("fresh transaction");
            for _ in 0..2 {
                assert_eq!(
                    transaction
                        .row_conflicts("items", &key(ids[0]))
                        .await
                        .expect("real conflict"),
                    vec!["label"]
                );
                let results = transaction
                    .translate_and_execute("SELECT id FROM other", &SqlTranslator)
                    .await
                    .expect("other schema from complete catalog");
                assert_eq!(results[0].rows, vec![key(ids[1])]);
            }
            assert_eq!(
                reads.take(),
                (1, 1, 2),
                "each new transaction loads once, never caches conflict results"
            );
            transaction.rollback().await.expect("finish snapshot");
        }
    });
}

#[test]
#[allow(
    clippy::large_futures,
    reason = "sequential integration test operations"
)]
fn cached_catalog_stays_with_its_kernel_snapshot_and_next_transaction_is_fresh() {
    block_on(async {
        let (engine, _, reads, ids) = fixture().await;
        let mut old = engine.transaction().await.expect("earlier snapshot");
        old.translate_and_execute("SELECT * FROM items", &SqlTranslator)
            .await
            .expect("warm catalog");
        engine
            .resolve_row(
                "items",
                &key(ids[0]),
                vec![("label".into(), Value::from("current"))],
            )
            .await
            .expect("external explicit resolution");
        engine
            .translate_and_execute(
                "ALTER TABLE items ADD COLUMN extra TEXT DEFAULT 'fresh'",
                &SqlTranslator,
            )
            .await
            .expect("external catalog commit");
        reads.take();
        let previous = old
            .translate_and_execute("SELECT * FROM items", &SqlTranslator)
            .await
            .expect("old coherent snapshot");
        assert_eq!(previous[0].columns.len(), 2);
        assert_eq!(
            old.row_conflicts("items", &key(ids[0]))
                .await
                .expect("old row still conflicted"),
            vec!["label"]
        );
        assert_eq!(reads.take(), (0, 0, 1));
        old.rollback().await.expect("finish old snapshot");
        let mut fresh = engine.transaction().await.expect("new snapshot");
        assert_eq!(
            fresh
                .row_conflicts("items", &key(ids[0]))
                .await
                .expect("fresh resolution"),
            [] as [String; 0]
        );
        let current = fresh
            .translate_and_execute("SELECT label, extra FROM items", &SqlTranslator)
            .await
            .expect("current schema and defaults");
        assert_eq!(current[0].rows, vec![Row::from(["current", "fresh"])]);
        assert_eq!(reads.take(), (1, 1, 1));
        fresh.rollback().await.expect("finish fresh snapshot");
    });
}

#[test]
#[allow(
    clippy::large_futures,
    reason = "sequential integration test operations"
)]
fn only_ddl_invalidates_the_catalog_in_mixed_batches() {
    block_on(async {
        let (engine, _, reads, ids) = fixture().await;
        engine
            .resolve_row(
                "items",
                &key(ids[0]),
                vec![("label".into(), Value::from("settled"))],
            )
            .await
            .expect("resolve before ordinary DML");
        let mut transaction = engine.transaction().await.expect("mutable snapshot");
        transaction
            .row_conflicts("items", &key(ids[0]))
            .await
            .expect("warm conflicts");
        transaction
            .translate_and_execute("UPDATE items SET label = 'written'", &SqlTranslator)
            .await
            .expect("DML");
        reads.take();
        let results = transaction
            .translate_and_execute("SELECT label FROM items", &SqlTranslator)
            .await
            .expect("read own write");
        assert_eq!(results[0].rows, vec![Row::from(["written"])]);
        assert_eq!(
            transaction
                .row_conflicts("items", &key(ids[0]))
                .await
                .expect("DML conflict inspection"),
            [] as [String; 0]
        );
        assert_eq!(reads.take(), (0, 0, 1), "DML keeps the schema");
        transaction
            .translate_and_execute(
                "ALTER TABLE items ADD COLUMN extra TEXT DEFAULT 'default'",
                &SqlTranslator,
            )
            .await
            .expect("DDL");
        reads.take();
        assert_eq!(
            transaction
                .row_conflicts("items", &key(ids[0]))
                .await
                .expect("conflict-first after DDL"),
            [] as [String; 0]
        );
        let results = transaction
            .translate_and_execute("SELECT label, extra FROM items", &SqlTranslator)
            .await
            .expect("DDL default");
        assert_eq!(results[0].rows, vec![Row::from(["written", "default"])]);
        assert_eq!(reads.take(), (1, 1, 1));
        let results = transaction.translate_and_execute("SELECT * FROM items; ALTER TABLE items ADD COLUMN amount INTEGER DEFAULT 7; SELECT * FROM items; UPDATE items SET label = 'mixed'", &SqlTranslator).await.expect("mixed batch");
        assert_eq!(results[0].columns.len(), 3);
        assert_eq!(results[2].columns.len(), 4);
        assert_eq!(results[2].rows[0].values[3], Value::Integer(7));
        reads.take();
        assert_eq!(
            transaction
                .row_conflicts("items", &key(ids[0]))
                .await
                .expect("after mixed final write"),
            [] as [String; 0]
        );
        assert_eq!(reads.take(), (0, 0, 1));
        transaction
            .rollback()
            .await
            .expect("rollback local changes");
    });
}

#[test]
#[allow(
    clippy::large_futures,
    reason = "sequential integration test operations"
)]
fn failed_write_cannot_use_cached_catalog_or_commit_partial_changes() {
    block_on(async {
        let (engine, _, reads, ids) = fixture().await;
        let mut transaction = engine.transaction().await.expect("transaction");
        transaction
            .translate_and_execute("SELECT * FROM items", &SqlTranslator)
            .await
            .expect("warm catalog");
        transaction
            .translate_and_execute(
                "ALTER TABLE items ADD COLUMN extra TEXT; UPDATE missing SET label = 'bad'",
                &SqlTranslator,
            )
            .await
            .expect_err("failed batch");
        reads.take();
        transaction
            .row_conflicts("items", &key(ids[0]))
            .await
            .expect_err("aborted conflict inspection");
        transaction
            .translate_and_execute("SELECT * FROM items", &SqlTranslator)
            .await
            .expect_err("aborted SELECT");
        assert_eq!(reads.take(), (0, 0, 0));
        transaction
            .commit()
            .await
            .expect_err("aborted writes roll back");
        let results = engine
            .translate_and_execute("SELECT * FROM items", &SqlTranslator)
            .await
            .expect("no partial DDL");
        assert_eq!(results[0].columns.len(), 2);
        assert_eq!(
            engine
                .row_conflicts("items", &key(ids[0]))
                .await
                .expect("original conflict"),
            vec!["label"]
        );
    });
}

#[test]
#[allow(
    clippy::large_futures,
    reason = "sequential integration test operations"
)]
fn cancelled_data_writes_keep_the_catalog_and_read_current_rows() {
    block_on(async {
        let (engine, _, reads, ids) = fixture().await;
        engine
            .resolve_row(
                "items",
                &key(ids[0]),
                vec![("label".into(), Value::from("settled"))],
            )
            .await
            .expect("resolve before cancellable DML");
        let mut transaction = engine.transaction().await.expect("transaction");
        transaction
            .translate_and_execute("SELECT * FROM items", &SqlTranslator)
            .await
            .expect("warm catalog");
        reads.pause_ensure.store(true, Ordering::Relaxed);
        assert!(
            transaction
                .translate_and_execute("UPDATE items SET label = 'not reached'", &SqlTranslator)
                .now_or_never()
                .is_none()
        );
        reads.take();
        assert_eq!(
            transaction
                .row_conflicts("items", &key(ids[0]))
                .await
                .expect("inspect after cancelled ensure"),
            [] as [String; 0]
        );
        assert_eq!(
            reads.take(),
            (0, 0, 1),
            "ensuring storage does not change the schema"
        );
        reads.pause_merge.store(true, Ordering::Relaxed);
        assert!(
            transaction
                .translate_and_execute("UPDATE items SET label = 'cancelled'", &SqlTranslator)
                .now_or_never()
                .is_none()
        );
        reads.take();
        let results = transaction
            .translate_and_execute("SELECT label FROM items", &SqlTranslator)
            .await
            .expect("partially staged actual write is read afresh");
        assert_eq!(results[0].rows, vec![Row::from(["cancelled"])]);
        assert_eq!(
            transaction
                .row_conflicts("items", &key(ids[0]))
                .await
                .expect("inspect actual changed row"),
            [] as [String; 0]
        );
        assert_eq!(reads.take(), (0, 0, 1));
        transaction
            .rollback()
            .await
            .expect("discard cancelled mutation");
        let results = engine
            .translate_and_execute("SELECT label FROM items", &SqlTranslator)
            .await
            .expect("rollback retains committed value");
        assert_eq!(results[0].rows, vec![Row::from(["settled"])]);
    });
}

#[test]
#[allow(
    clippy::large_futures,
    reason = "sequential integration test operations"
)]
fn malformed_unrelated_live_catalogs_are_rejected_by_select_and_conflict_initializers() {
    block_on(async {
        for (storage, message) in [
            (ENGINE_TABLES_STORAGE, "Invalid table name"),
            (ENGINE_TABLE_FIELDS_STORAGE, "Invalid column table identity"),
        ] {
            let (engine, kernel, _, _) = fixture().await;
            let codec = AutomergeRowCodec::new();
            let mut raw = kernel
                .write_transaction()
                .await
                .expect("malformed catalog fixture");
            codec
                .put_row(
                    &mut raw,
                    storage,
                    id(90),
                    Row::new(vec![Value::Integer(42)]),
                )
                .await
                .expect("unrelated malformed row");
            raw.commit().await.expect("commit malformed catalog");
            let mut transaction = engine.transaction().await.expect("conflict-first snapshot");
            for _ in 0..2 {
                let error = transaction
                    .row_conflicts("items", &Row::new(vec![Value::Bool(true)]))
                    .await
                    .expect_err("complete catalog validation precedes key validation");
                assert_eq!(error.to_string(), format!("Error: {message}"));
            }
            transaction
                .rollback()
                .await
                .expect("finish rejected inspection");
            let mut transaction = engine.transaction().await.expect("SELECT-first snapshot");
            let error = transaction
                .translate_and_execute("SELECT * FROM items LIMIT 0", &SqlTranslator)
                .await
                .expect_err("SELECT validates unrelated live catalog");
            assert_eq!(error.to_string(), format!("Error: {message}"));
            transaction.rollback().await.expect("finish failed SELECT");
        }
    });
}

#[test]
#[allow(
    clippy::large_futures,
    reason = "sequential integration test operations"
)]
fn cached_reads_preserve_defaults_row_tombstones_and_deleted_catalog_filtering() {
    block_on(async {
        let (engine, kernel, reads, ids) = fixture().await;
        engine
            .translate_and_execute(
                "ALTER TABLE items ADD COLUMN extra TEXT DEFAULT 'default'; DELETE FROM other",
                &SqlTranslator,
            )
            .await
            .expect("default and row tombstone");
        let codec = AutomergeRowCodec::new();
        let mut raw = kernel
            .write_transaction()
            .await
            .expect("deleted catalog fixture");
        for (offset, storage) in [
            (90, ENGINE_TABLES_STORAGE),
            (91, ENGINE_TABLE_FIELDS_STORAGE),
        ] {
            codec
                .put_row(
                    &mut raw,
                    storage,
                    id(offset),
                    Row::new(vec![Value::Integer(42)]),
                )
                .await
                .expect("malformed catalog row");
            codec
                .delete_row(&mut raw, storage, &id(offset))
                .await
                .expect("deleted catalog row is not live schema");
        }
        raw.commit().await.expect("catalog tombstones");
        reads.take();
        let mut transaction = engine.transaction().await.expect("snapshot");
        assert_eq!(
            transaction
                .row_conflicts("items", &key(ids[0]))
                .await
                .expect("live conflict"),
            vec!["label"]
        );
        let results = transaction
            .translate_and_execute(
                "SELECT extra FROM items; SELECT * FROM other",
                &SqlTranslator,
            )
            .await
            .expect("defaults and deleted rows");
        assert_eq!(results[0].rows, vec![Row::from(["default"])]);
        assert_eq!(results[1].rows, [] as [value::Row; 0]);
        assert_eq!(
            transaction
                .row_conflicts("other", &key(ids[1]))
                .await
                .expect("pruned tombstone has no live conflict chunks"),
            Vec::<String>::new()
        );
        assert_eq!(reads.take(), (1, 1, 2));
        transaction.rollback().await.expect("finish snapshot");
    });
}

#[test]
#[allow(
    clippy::large_futures,
    reason = "sequential integration test operations"
)]
fn cached_schema_does_not_skip_malformed_nonmatching_row_decoding() {
    block_on(async {
        let (engine, kernel, reads, ids) = fixture().await;
        let mut raw = kernel
            .write_transaction()
            .await
            .expect("malformed row fixture");
        let mut malformed = AutoCommit::new();
        malformed.put(ROOT, "label", 42_i64).expect("non-byte cell");
        {
            let changes =
                AutomergeChangeStore::new(engine::BytesTableTransaction::new(&mut raw, "items"));
            let mut documents = AutomergeBTreeTransaction::new(
                changes,
                automerge::ActorId::from(vec![9; 16]),
                ThresholdPolicy::default(),
            );
            documents
                .insert(id(99).as_bytes().to_vec(), malformed)
                .await
                .expect("raw malformed user row");
        };
        raw.commit().await.expect("commit malformed row");
        reads.take();
        let mut transaction = engine.transaction().await.expect("snapshot");
        transaction
            .translate_and_execute("SELECT * FROM items LIMIT 0", &SqlTranslator)
            .await
            .expect("metadata-only read warms catalog");
        assert_eq!(
            transaction
                .row_conflicts("items", &key(ids[0]))
                .await
                .expect("good row still inspected"),
            vec!["label"]
        );
        transaction
            .translate_and_execute("SELECT * FROM items WHERE label = 'left'", &SqlTranslator)
            .await
            .expect_err("nonmatching malformed row is still decoded");
        assert_eq!(reads.take(), (1, 1, 1));
        transaction.rollback().await.expect("finish rejected read");
    });
}

#[test]
fn catalog_changes_take_effect_before_the_next_write() {
    block_on(async {
        let engine = Engine::new(InMemoryKernel::new(), AutomergeRowCodec::new());
        let results = engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT);
             INSERT INTO items (label) VALUES ('first');
             ALTER TABLE items ADD COLUMN weight INTEGER DEFAULT 1;
             INSERT INTO items (label, weight) VALUES ('next', 2);
             CREATE UNIQUE INDEX weights ON items (weight);
             INSERT INTO items (label, weight) VALUES ('last', 3);
             DROP INDEX weights;
             INSERT INTO items (label, weight) VALUES ('duplicate', 3) RETURNING weight;
             DROP TABLE items;
             CREATE TABLE items (id UUID PRIMARY KEY, replacement TEXT);
             INSERT INTO items (replacement) VALUES ('new') RETURNING replacement",
                &SqlTranslator,
            )
            .await
            .expect("writes follow the active schema and index constraints");
        assert_eq!(results[7].rows, vec![Row::from([3])]);
        assert_eq!(results[10].rows, vec![Row::from(["new"])]);
    });
}

#[test]
#[allow(
    clippy::large_futures,
    reason = "sequential integration test operations"
)]
fn new_unique_index_rejects_duplicates_after_warming_the_write_catalog() {
    block_on(async {
        let engine = Engine::new(InMemoryKernel::new(), AutomergeRowCodec::new());
        engine
            .translate_and_execute(
                "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT)",
                &SqlTranslator,
            )
            .await
            .expect("create table");
        let mut tx = engine.transaction().await.expect("transaction");
        let insert = "INSERT INTO items (label) VALUES ('first')";
        tx.translate_and_execute(insert, &SqlTranslator)
            .await
            .expect("warm write catalog");
        tx.translate_and_execute(
            "CREATE UNIQUE INDEX labels ON items (label)",
            &SqlTranslator,
        )
        .await
        .expect("index existing row");
        let error = tx
            .translate_and_execute(insert, &SqlTranslator)
            .await
            .expect_err("new index must reject duplicate");
        assert!(matches!(
            error,
            EngineError::InvalidQuery("Unique index violation")
        ));
        tx.rollback().await.expect("rollback failed insert");
    });
}
