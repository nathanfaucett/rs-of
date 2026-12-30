use automerge::AutoCommit;
use btree::{BTreeError, InMemoryBTree};
use futures::executor::block_on;
use leb128::write;
use ofdb_kv_store::{ChangeApply, HistoryExport, KvStore, NativeChange};
use sha2::Digest;
use value::Value;

fn timestamp() -> uuid::Timestamp {
    uuid::Timestamp::now(uuid::NoContext)
}

#[test]
fn one_blob_edit_costs_few_operations() {
    block_on(async {
        let store = KvStore::new(InMemoryBTree::new(), timestamp);
        // A File System metadata record is a JSON Blob of a few hundred bytes.
        for edit in 0..600_u32 {
            // Consecutive records share almost no bytes.
            let mut state = edit + 1;
            let record = (0..400)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    state.to_le_bytes()[0]
                })
                .collect();
            let mut tx = store.transaction().await.expect("open edit");
            tx.set("file", Value::Blob(record), None)
                .await
                .unwrap_or_else(|error| panic!("edit {edit}: {error}"));
            tx.commit().await.expect("commit edit");
        }
    });
}

type Store = KvStore<InMemoryBTree<Vec<u8>, Vec<u8>>>;

async fn write(store: &Store, value: Value) -> btree::BTreeResult<()> {
    let mut tx = store.transaction().await.expect("open write");
    tx.set("file", value, None).await?;
    tx.commit().await
}

async fn copy(from: &Store, to: &Store) {
    let read = from.read_snapshot().await.expect("open export");
    let HistoryExport::Snapshot { key, payload } = read
        .export_history("file", None)
        .await
        .expect("export history")
    else {
        panic!("expected a snapshot");
    };
    let changes = AutoCommit::load(&payload)
        .expect("load snapshot")
        .get_changes(&[])
        .iter()
        .map(|change| NativeChange {
            hash: change.hash().0,
            deps: change.deps().iter().map(|hash| hash.0).collect(),
            payload: change.raw_bytes().to_vec(),
        })
        .collect::<Vec<_>>();
    let mut tx = to.transaction().await.expect("open import");
    assert_eq!(
        tx.import_changes(&key.id, &changes)
            .await
            .expect("import peer"),
        ChangeApply::Applied
    );
    tx.commit().await.expect("commit import");
}

#[test]
fn two_full_histories_merge_and_stay_deletable() {
    block_on(async {
        let left = KvStore::new(InMemoryBTree::new(), timestamp);
        let right = KvStore::new(InMemoryBTree::new(), timestamp);
        write(&left, Value::Null).await.expect("create key");
        copy(&left, &right).await;
        for (store, mark) in [(&left, "l"), (&right, "r")] {
            let mut edits = 0;
            loop {
                let text = format!("{edits}{mark}").repeat(500_000);
                match write(store, Value::Text(text)).await {
                    Ok(()) => edits += 1,
                    Err(BTreeError::Capacity { item, .. }) => {
                        assert_eq!(item, "Generation history bytes");
                        break;
                    }
                    Err(error) => panic!("{error}"),
                }
            }
            assert!(edits >= 4);
        }

        copy(&right, &left).await;
        write(&left, Value::Null)
            .await
            .expect_err("a merged history admits no more live edits");
        let mut tx = left.transaction().await.expect("open delete");
        tx.delete("file").await.expect("delete the merged history");
        tx.commit().await.expect("commit delete");
        copy(&left, &right).await;
        write(&right, Value::Null)
            .await
            .expect("a new Generation starts an empty history");
    });
}

#[test]
fn rejects_declared_operations_before_decode() {
    // One run can declare billions of operations in a few bytes.
    let change = run_length_change(u64::from(u32::MAX));
    block_on(async {
        let store = KvStore::new(InMemoryBTree::new(), timestamp);
        let mut tx = store.transaction().await.expect("open import");
        let id = ofdb_kv_store::encode_document_id("key", uuid::Uuid::now_v7());
        assert!(matches!(
            tx.import_changes(&id, &[change]).await,
            Err(BTreeError::Capacity {
                item: "Generation operations",
                ..
            })
        ));
    });
}

/// A hand-built change chunk: `count` identical `put`s on the root object.
fn run_length_change(count: u64) -> NativeChange {
    let run = |value: &[u8]| {
        let mut column = Vec::new();
        write::signed(&mut column, i64::try_from(count).expect("small count")).expect("write run");
        column.extend_from_slice(value);
        column
    };
    let mut insert = Vec::new();
    write::unsigned(&mut insert, count).expect("write boolean run");
    // Column specifications: key string, insert, action, value metadata, predecessor count.
    let columns = [
        (21_u8, run(b"\x05value")),
        (52, insert),
        (66, run(&[1])),
        (86, run(&[0])),
        (112, run(&[0])),
    ];
    // Dependencies, actor, sequence, first op, time, message, and other actors.
    let mut body = vec![0, 1, 7, 1, 1, 0, 0, 0];
    body.push(5);
    for (spec, column) in &columns {
        body.push(*spec);
        body.push(u8::try_from(column.len()).expect("short column"));
    }
    for (_, column) in columns {
        body.extend(column);
    }
    let mut hashed = vec![1, u8::try_from(body.len()).expect("short body")];
    hashed.extend(body);
    let hash: [u8; 32] = sha2::Sha256::digest(&hashed).into();
    let mut payload = vec![0x85, 0x6f, 0x4a, 0x83];
    payload.extend_from_slice(&hash[..4]);
    payload.extend(hashed);
    NativeChange {
        hash,
        deps: Vec::new(),
        payload,
    }
}
