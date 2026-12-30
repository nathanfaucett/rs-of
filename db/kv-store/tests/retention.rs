#![allow(
    clippy::large_futures,
    reason = "fixtures exercise transactions against dedicated Redb tables"
)]

use std::{env, fs, sync::Arc};

use automerge::{AutoCommit, ReadDoc};
use btree::{BTreeRead, BTreeTransaction};
use btree_automerge::{AutomergeChangeStore, DocumentChangeKey, ThresholdPolicy, run_compaction};
use btree_redb::{Bytes, RedbByteBTree, table_definition};
use futures::{TryStreamExt, executor::block_on};
use ofdb_kv_store::{ChangeApply, HistoryExport, KvStore, tracks_commit_key};
use redb::Database;
use uuid::Uuid;
use value::Value;

fn timestamp() -> uuid::Timestamp {
    uuid::Timestamp::now(uuid::NoContext)
}

#[test]
#[allow(
    clippy::too_many_lines,
    clippy::significant_drop_tightening,
    reason = "one end-to-end workload consumes each transaction at commit"
)]
fn local_and_replicated_edits_retain_one_snapshot_and_one_writer_actor() {
    block_on(async {
        let path = env::temp_dir().join(format!("kv-retention-{}.db", Uuid::now_v7()));
        let db = Arc::new(Database::create(&path).expect("create Redb database"));
        let setup = db.begin_write().expect("open setup transaction");
        for name in ["source", "replica"] {
            setup
                .open_table(table_definition::<Bytes, Vec<u8>>(name))
                .expect("create table");
        }
        setup.commit().expect("commit setup");
        let source_tree = RedbByteBTree::new(Arc::clone(&db), "source");
        let replica_tree = RedbByteBTree::new(Arc::clone(&db), "replica")
            .with_invalidation_filter(tracks_commit_key);
        let source = KvStore::new(source_tree.clone(), timestamp);
        let replica = KvStore::new(replica_tree.clone(), timestamp);
        let mut remote = None;
        for edit in 1..=1000 {
            let mut tx = source.transaction().await.expect("local edit transaction");
            tx.set("key", Value::Integer(edit), None)
                .await
                .expect("local edit");
            tx.commit().await.expect("commit local edit");
            let export = {
                let read = source.read_snapshot().await.expect("open export snapshot");
                read.export_history(
                    "key",
                    remote
                        .as_ref()
                        .map(|(id, heads): &(Vec<u8>, Vec<[u8; 32]>)| {
                            (id.as_slice(), heads.as_slice())
                        }),
                )
                .await
                .expect("export history")
            };
            let mut tx = replica.transaction().await.expect("replica transaction");
            match export {
                HistoryExport::Snapshot { key, payload } => {
                    assert_eq!(edit, 1);
                    let mut doc = AutoCommit::load(&payload).expect("load wire bootstrap");
                    tx.import_snapshot((key, doc.save()))
                        .await
                        .expect("bootstrap replica");
                }
                HistoryExport::Changes { id, changes } => {
                    assert_eq!(
                        changes.len(),
                        1,
                        "one new native change after a common frontier"
                    );
                    assert_eq!(
                        tx.import_changes(&id, &changes).await.expect("apply delta"),
                        ChangeApply::Applied
                    );
                    if matches!(edit, 100 | 1000) {
                        tx.commit().await.expect("commit delta");
                        let before = replica_tree.change_signal().revision();
                        let mut replay = replica.transaction().await.expect("start replay");
                        assert_eq!(
                            replay
                                .import_changes(&id, &changes)
                                .await
                                .expect("replay delta"),
                            ChangeApply::Applied
                        );
                        replay.commit().await.expect("commit replay");
                        assert_eq!(
                            replica_tree.change_signal().revision(),
                            before,
                            "known replay cannot invalidate"
                        );

                        measure("local", &source, &source_tree, edit).await;
                        measure("replica", &replica, &replica_tree, edit).await;
                        remote = replica
                            .read_snapshot()
                            .await
                            .expect("open replica view")
                            .heads("key")
                            .await
                            .expect("read frontier");
                        continue;
                    }
                }
                HistoryExport::Unchanged => panic!("each edit must advance history"),
            }
            tx.commit().await.expect("commit remote edit");
            remote = replica
                .read_snapshot()
                .await
                .expect("open replica view")
                .heads("key")
                .await
                .expect("read frontier");
        }
        drop((source, replica, source_tree, replica_tree, db));

        let db = Arc::new(Database::open(&path).expect("reopen compacted Redb"));
        let replica = KvStore::new(RedbByteBTree::new(db, "replica"), timestamp);
        assert_eq!(
            replica
                .read_key("key", 0)
                .await
                .expect("read reopened value"),
            Some(Value::Integer(1000))
        );
        let mut tx = replica
            .transaction()
            .await
            .expect("open delete transaction");
        tx.delete("key").await.expect("delete");
        let (_, bytes) = tx
            .export_snapshot("key")
            .await
            .expect("read delete history")
            .expect("retained tombstone");
        assert_eq!(
            AutoCommit::load(&bytes)
                .expect("decode tombstone")
                .stats()
                .num_actors,
            2,
            "reopened handle has its own actor"
        );
        tx.commit().await.expect("commit delete");
        assert_eq!(
            replica.read_key("key", 0).await.expect("read tombstone"),
            None
        );
        drop(replica);
        fs::remove_file(path).expect("remove Redb fixture");
    });
}

async fn measure(label: &str, store: &KvStore<RedbByteBTree>, tree: &RedbByteBTree, edits: i64) {
    let export = store
        .read_snapshot()
        .await
        .expect("open snapshot")
        .export_snapshots()
        .await
        .expect("read canonical snapshot");
    let (key, canonical) = &export[0];
    let stats = AutoCommit::load(canonical)
        .expect("decode canonical")
        .stats();
    assert_eq!(stats.num_actors, 1);
    assert_eq!(stats.num_changes, edits.unsigned_abs());
    assert_eq!(
        store.read_key("key", 0).await.expect("read current value"),
        Some(Value::Integer(edits))
    );

    let records = AutomergeChangeStore::new(tree)
        .range(DocumentChangeKey::range_for(&key.id))
        .try_collect::<Vec<_>>()
        .await
        .expect("read physical history");
    assert_eq!(
        records
            .iter()
            .filter(|(key, _)| key.r#type.is_snapshot())
            .count(),
        1
    );
    assert!(records.len() <= ThresholdPolicy::DEFAULT_COUNT);
    let retained: usize = records
        .iter()
        .map(|(key, value)| key.encode_ordered().len() + value.len())
        .sum();
    assert!(retained <= canonical.len() + ThresholdPolicy::DEFAULT_BYTES + 100 * 128);
    println!(
        "{label} edits={edits} actors={} history_records={} canonical_bytes={} retained_history_bytes={retained}",
        stats.num_actors,
        records.len(),
        canonical.len()
    );
}

#[test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "commit consumes the Redb transaction"
)]
fn recompacting_the_same_heads_preserves_the_replacement_snapshot() {
    use btree::BTree;

    block_on(async {
        let path = env::temp_dir().join(format!("kv-compaction-{}.db", Uuid::now_v7()));
        let db = Arc::new(Database::create(&path).expect("create Redb"));
        let setup = db.begin_write().expect("open setup transaction");
        setup
            .open_table(table_definition::<Bytes, Vec<u8>>("kv"))
            .expect("create table");
        setup.commit().expect("commit setup");
        let tree = RedbByteBTree::new(db, "kv").with_invalidation_filter(tracks_commit_key);
        let store = KvStore::new(tree.clone(), timestamp);
        let mut tx = store.transaction().await.expect("open seed transaction");
        tx.set("key", Value::Integer(1), None)
            .await
            .expect("set key");
        let (key, snapshot) = tx
            .export_snapshot("key")
            .await
            .expect("export snapshot")
            .expect("key");
        tx.commit().await.expect("commit seed");

        let mut physical =
            AutomergeChangeStore::new(tree.transaction().await.expect("open physical transaction"));
        let mut doc = AutoCommit::load(&snapshot).expect("load exported snapshot");
        let delta = doc.get_changes(&[])[0].raw_bytes().to_vec();
        let before = tree.change_signal().revision();
        for index in 0..=128_u8 {
            let history_key = DocumentChangeKey::new_incremental(key.id.clone(), [index; 32]);
            physical
                .insert(history_key, delta.clone())
                .await
                .expect("add redundant delta");
        }
        physical.commit().await.expect("commit redundant deltas");
        assert_eq!(tree.change_signal().revision(), before);

        let mut physical = AutomergeChangeStore::new(
            tree.transaction()
                .await
                .expect("open compaction transaction"),
        );
        run_compaction(&mut physical, &key.id, &mut doc)
            .await
            .expect("compact existing snapshot");
        physical.commit().await.expect("commit compaction");
        assert_eq!(tree.change_signal().revision(), before);
        assert_eq!(
            store
                .read_key("key", 0)
                .await
                .expect("read compacted snapshot"),
            Some(Value::Integer(1))
        );
        drop((store, tree));
        fs::remove_file(path).expect("remove Redb fixture");
    });
}
