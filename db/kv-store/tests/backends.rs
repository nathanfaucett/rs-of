use std::{
    env, fs,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use btree_redb::{Bytes, RedbByteBTree, table_definition};
use futures::executor::block_on;
use ofdb_kv_store::KvStore;
use redb::Database;
use uuid::Uuid;
use value::Value;

fn test_timestamp_provider() -> uuid::Timestamp {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let millis = NEXT.fetch_add(1, Ordering::Relaxed);
    uuid::Timestamp::from_unix_time(
        1_700_000_000 + millis / 1_000,
        (millis % 1_000) as u32 * 1_000_000,
        0,
        0,
    )
}

#[test]
#[ignore = "native Redb integration test"]
#[allow(
    clippy::large_futures,
    reason = "sequential native backend integration test"
)]
#[allow(
    clippy::significant_drop_tightening,
    reason = "test transactions are consumed by commit or rollback"
)]
fn redb_public_api_persists_live_values_and_tombstones_after_reopen() {
    block_on(async {
        let path = env::temp_dir().join(format!("kv-{}.db", Uuid::now_v7()));
        let db = Arc::new(Database::create(&path).unwrap());
        let table = "kv-data";
        let tx = db.begin_write().unwrap();
        tx.open_table(table_definition::<Bytes, Vec<u8>>(table))
            .unwrap();
        tx.commit().unwrap();
        let store = KvStore::new(
            RedbByteBTree::new(Arc::clone(&db), table),
            test_timestamp_provider,
        );

        let mut write = store.transaction().await.unwrap();
        write
            .set("live", Value::Blob(vec![1, 2]), None)
            .await
            .unwrap();
        write
            .set("deleted", Value::Blob(vec![3]), None)
            .await
            .unwrap();
        write.delete("deleted").await.unwrap();
        write
            .set("expired", Value::Blob(vec![4]), Some(10))
            .await
            .unwrap();
        write
            .set("other", Value::Blob(vec![5]), None)
            .await
            .unwrap();
        write
            .set("recreated", Value::Blob(vec![6]), None)
            .await
            .unwrap();
        write.delete("recreated").await.unwrap();
        write
            .set("recreated", Value::Blob(vec![7]), None)
            .await
            .unwrap();
        assert_eq!(
            write.get("recreated", 0).await.unwrap(),
            Some(Value::Blob(vec![7]))
        );
        assert_eq!(write.get("expired", 10).await.unwrap(), None);
        assert_eq!(
            write.scan_prefix("live", 0).await.unwrap(),
            vec![("live".into(), Value::Blob(vec![1, 2]))]
        );
        write.commit().await.unwrap();
        drop(store);
        drop(db);

        let db = Arc::new(Database::open(&path).unwrap());
        let store = KvStore::new(
            RedbByteBTree::new(Arc::clone(&db), table),
            test_timestamp_provider,
        );
        let read = store.transaction().await.unwrap();
        assert_eq!(
            read.get("live", 0).await.unwrap(),
            Some(Value::Blob(vec![1, 2]))
        );
        assert_eq!(read.get("deleted", 0).await.unwrap(), None);
        assert_eq!(
            read.get("recreated", 0).await.unwrap(),
            Some(Value::Blob(vec![7]))
        );
        assert_eq!(
            read.get("expired", 9).await.unwrap(),
            Some(Value::Blob(vec![4]))
        );
        assert_eq!(read.get("expired", 10).await.unwrap(), None);
        read.rollback().await.unwrap();
        drop(store);
        drop(db);
        fs::remove_file(path).unwrap();
    });
}

#[test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "each transaction is consumed at commit"
)]
fn redb_read_snapshot_keeps_its_view_while_another_key_commits() {
    block_on(async {
        let path = env::temp_dir().join(format!("kv-snapshot-{}.db", Uuid::now_v7()));
        let db = Arc::new(Database::create(&path).expect("create Redb database"));
        let table = "kv-data";
        let tx = db.begin_write().expect("create table transaction");
        tx.open_table(table_definition::<Bytes, Vec<u8>>(table))
            .expect("open KV table");
        tx.commit().expect("commit KV table");
        let store = KvStore::new(RedbByteBTree::new(db, table), test_timestamp_provider);
        let mut tx = store.transaction().await.expect("open seed transaction");
        tx.set("a", Value::Integer(1), None)
            .await
            .expect("seed key");
        tx.commit().await.expect("commit seed");

        let read = store.read_snapshot().await.expect("open read snapshot");
        let before = read
            .summaries(None, None, 10, 4096)
            .await
            .expect("read seed");
        let writer = store.clone();
        let (done, wait) = mpsc::channel();
        let thread = thread::spawn(move || {
            block_on(async {
                let mut tx = writer.transaction().await.expect("open write during read");
                tx.set("b", Value::Integer(2), None)
                    .await
                    .expect("write another key");
                tx.commit().await.expect("commit during read");
            });
            done.send(()).expect("report writer success");
        });
        let committed = wait.recv_timeout(Duration::from_secs(5));
        let paused_scan = read.scan_all(0).await;
        let paused_summaries = read.summaries(None, None, 10, 4096).await;
        drop(read);
        thread.join().expect("writer joined");

        committed.expect("writer can commit with the read snapshot open");
        assert_eq!(
            paused_scan.expect("scan same snapshot"),
            vec![("a".into(), Value::Integer(1))]
        );
        assert_eq!(paused_summaries.expect("discover same snapshot"), before);
        assert_eq!(
            store.read_key("b", 0).await.expect("read committed key"),
            Some(Value::Integer(2))
        );
        drop(store);
        fs::remove_file(path).expect("remove test database");
    });
}

#[test]
fn current_summaries_and_a_short_page_skip_excluded_history() {
    use automerge::{AutoCommit, ReadDoc};
    use btree::{BTree, BTreeTransaction};
    use ofdb_kv_store::{HistoryExport, KvHistorySummary};

    block_on(async {
        let tree = btree::InMemoryBTree::new();
        let store = KvStore::new(tree.clone(), test_timestamp_provider);
        let mut tx = store.transaction().await.expect("write transaction");
        tx.set("a", Value::Integer(1), None)
            .await
            .expect("first key");
        for value in 0..24 {
            tx.set(
                "z",
                Value::Text(char::from(b'a' + value).to_string().repeat(8192)),
                None,
            )
            .await
            .expect("long history");
        }
        let (_, payload) = tx
            .export_snapshot("z")
            .await
            .expect("export large history")
            .expect("large history");
        let mut document = AutoCommit::load(&payload).expect("decode large history");
        assert_eq!(document.stats().num_changes, 24);
        let bootstrap = document
            .get_changes(&[])
            .iter()
            .map(|change| (change.hash().0, change.raw_bytes().to_vec()))
            .collect::<Vec<_>>();
        let initial_heads = [bootstrap[0].0];
        tx.commit().await.expect("commit keys");

        let view = store.read_snapshot().await.expect("open read snapshot");
        let (id, heads) = view
            .heads("z")
            .await
            .expect("read heads")
            .expect("stored heads");
        let HistoryExport::Changes { changes, .. } = view
            .export_history("z", Some((&id, &initial_heads)))
            .await
            .expect("export after known frontier")
        else {
            panic!("expected native delta");
        };
        assert_eq!(
            changes
                .into_iter()
                .map(|change| (change.hash, change.payload))
                .collect::<Vec<_>>(),
            bootstrap[1..]
        );
        drop(view);

        let mut tx = tree.transaction().await.expect("open backend fixture");
        // A read that loads excluded history receives this failure. The summary remains valid.
        let snapshot_key = ofdb_kv_store::DocumentChangeKey::new_snapshot(
            id.clone(),
            btree_automerge::hash_heads(initial_heads.into_iter().map(automerge::ChangeHash)),
        );
        tx.insert(snapshot_key.encode_ordered(), vec![1])
            .await
            .expect("damage excluded history");
        tx.commit().await.expect("commit fixture");

        let view = store.read_snapshot().await.expect("open read snapshot");
        let selected = ["a".to_owned(), "z".to_owned()];
        let all = view
            .summaries(None, None, 10, 4096)
            .await
            .expect("broad discovery");
        assert_eq!(all.len(), 2);
        let budget = size_of::<KvHistorySummary>() + all[0].id.len();
        assert_eq!(
            view.summaries(Some(&selected), None, 10, budget)
                .await
                .expect("bounded selected discovery"),
            all[..1]
        );
        assert_eq!(
            view.summaries(None, Some("a"), 10, budget)
                .await
                .expect("exclusive continuation"),
            all[1..]
        );
        assert!(matches!(
            view.export_history("z", Some((&id, &heads))).await,
            Ok(HistoryExport::Unchanged)
        ));
        assert_eq!(
            view.read_page(None, 1, 0).await.expect("one value"),
            vec![("a".into(), Some(Value::Integer(1)))]
        );
        view.get("z", 0)
            .await
            .expect_err("the excluded history would fail to load");
    });
}

#[test]
fn discovery_page_accounts_for_allocated_entries() {
    use ofdb_kv_store::KvHistorySummary;

    block_on(async {
        let store = KvStore::new(btree::InMemoryBTree::new(), test_timestamp_provider);
        let mut tx = store.transaction().await.expect("start transaction");
        for key in ["a", "b", "c", "d", "e"] {
            tx.set(key, Value::Integer(1), None)
                .await
                .expect("seed key");
        }
        tx.commit().await.expect("commit keys");

        let read = store.read_snapshot().await.expect("open read snapshot");
        let budget = (size_of::<KvHistorySummary>() + 19) * 5;
        let page = read
            .summaries(None, None, 10, budget)
            .await
            .expect("read summary page");
        assert_eq!(page.len(), 5);
        let allocated_bytes = page.capacity() * size_of::<KvHistorySummary>()
            + page
                .iter()
                .map(|summary| summary.id.capacity())
                .sum::<usize>();
        assert!(allocated_bytes <= budget);
    });
}
