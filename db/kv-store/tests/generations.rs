#![allow(
    clippy::large_futures,
    reason = "sequential fixtures exercise the native KV transaction API"
)]

use core::slice::from_ref;

use automerge::{AutoCommit, ROOT, ReadDoc};
use btree::{BTreeError, InMemoryBTree};
use futures::executor::block_on;
use ofdb_kv_store::{ChangeApply, KvStore, MAX_KEY_BYTES, decode_document_id};
use uuid::{Timestamp, Variant, Version};
use value::Value;

const fn frozen_timestamp() -> Timestamp {
    // Use the largest UUIDv7 payload so sampling again at this time cannot advance it.
    Timestamp::from_unix_time(1_700_000_000, 0, (1 << 74) - 1, 74)
}

#[test]
fn recreating_a_key_advances_its_generation_with_a_frozen_clock() {
    block_on(async {
        let store = KvStore::new(InMemoryBTree::new(), frozen_timestamp);
        let mut tx = store.transaction().await.expect("start transaction");
        let mut previous = None;
        for value in 0..8 {
            tx.set("key", Value::Integer(value), None)
                .await
                .expect("set key with a frozen clock");
            let history = tx
                .history("key")
                .await
                .expect("read history")
                .expect("key history");
            let (_, generation) = decode_document_id(&history.id).expect("decode generation");
            assert_eq!(generation.get_variant(), Variant::RFC4122);
            assert_eq!(generation.get_version(), Some(Version::SortRand));
            assert!(previous.is_none_or(|previous| generation > previous));
            previous = Some(generation);
            assert_eq!(
                tx.get("key", 0).await.expect("read key"),
                Some(Value::Integer(value))
            );
            tx.delete("key").await.expect("delete key");
        }
        tx.commit().await.expect("commit cycles");
    });
}

#[test]
fn a_newer_delta_with_missing_dependencies_leaves_the_transaction_intact() {
    block_on(async {
        let source = KvStore::new(InMemoryBTree::new(), || {
            Timestamp::from_unix_time(1_700_003_600, 0, 0, 0)
        });
        let mut tx = source
            .transaction()
            .await
            .expect("start source transaction");
        for value in [10, 11] {
            tx.set("key", Value::Integer(value), None)
                .await
                .expect("write source value");
        }
        let incoming = tx
            .history("key")
            .await
            .expect("read history")
            .expect("source history");
        let changes = tx
            .export_changes(&incoming.id, &[])
            .await
            .expect("export source changes");
        let delta = changes.last().expect("source delta");
        assert_ne!(delta.deps, [] as [[u8; 32]; 0]);
        tx.commit().await.expect("commit source");

        let target = KvStore::new(InMemoryBTree::new(), frozen_timestamp);
        let mut tx = target
            .transaction()
            .await
            .expect("start target transaction");
        tx.set("key", Value::Integer(1), None)
            .await
            .expect("seed target");
        tx.commit().await.expect("commit target");

        for (local_edit, expected_value) in [(None, 1), (Some(2), 2)] {
            let revision = target.change_signal().revision();
            let mut tx = target
                .transaction()
                .await
                .expect("start import transaction");
            if let Some(value) = local_edit {
                tx.set("key", Value::Integer(value), None)
                    .await
                    .expect("stage local edit");
            }
            let before = tx
                .history("key")
                .await
                .expect("read history")
                .expect("target history");
            assert!(incoming.id > before.id);
            assert_eq!(
                tx.import_changes(&incoming.id, from_ref(delta))
                    .await
                    .expect("check delta dependencies"),
                ChangeApply::MissingDependencies
            );
            assert_eq!(target.change_signal().revision(), revision);
            assert_eq!(tx.history("key").await.expect("read history"), Some(before));
            assert_eq!(
                tx.get("key", 0).await.expect("read transaction value"),
                Some(Value::Integer(expected_value))
            );
            tx.commit().await.expect("commit transaction");
            assert_eq!(
                target.change_signal().revision(),
                revision + u64::from(local_edit.is_some())
            );
            assert_eq!(
                target.read_key("key", 0).await.expect("read committed key"),
                Some(Value::Integer(expected_value))
            );
        }

        let mut tx = target.transaction().await.expect("start complete import");
        assert_eq!(
            tx.import_changes(&incoming.id, &changes)
                .await
                .expect("import complete history"),
            ChangeApply::Applied
        );
        tx.commit().await.expect("commit newer generation");
        assert_eq!(
            target.read_key("key", 0).await.expect("read newer value"),
            Some(Value::Integer(11))
        );
    });
}

#[test]
fn snapshots_exchange_with_only_current_value_fields() {
    block_on(async {
        let source = KvStore::new(InMemoryBTree::new(), frozen_timestamp);
        let mut tx = source
            .transaction()
            .await
            .expect("start source transaction");
        tx.set("key", Value::Integer(1), Some(10))
            .await
            .expect("set expiring value");
        let snapshot = tx
            .export_snapshot("key")
            .await
            .expect("export snapshot")
            .expect("key snapshot");
        tx.rollback().await.expect("close source transaction");
        let document = AutoCommit::load(&snapshot.1).expect("decode snapshot");
        let mut fields = document.keys(ROOT).collect::<Vec<_>>();
        fields.sort_unstable();
        assert_eq!(fields, ["expires_at", "tombstone", "value"]);

        let target = KvStore::new(InMemoryBTree::new(), frozen_timestamp);
        let mut tx = target
            .transaction()
            .await
            .expect("start target transaction");
        tx.import_snapshot(snapshot)
            .await
            .expect("import current snapshot");
        tx.commit().await.expect("commit import");
        assert_eq!(
            target.read_key("key", 9).await.expect("read before expiry"),
            Some(Value::Integer(1))
        );
        assert_eq!(
            target.read_key("key", 10).await.expect("read at expiry"),
            None
        );
    });
}

#[test]
fn key_limit_counts_utf8_bytes_without_staging_an_oversized_write() {
    block_on(async {
        let store = KvStore::new(InMemoryBTree::new(), frozen_timestamp);
        let boundary = "é".repeat(MAX_KEY_BYTES / "é".len());
        let oversized = format!("{boundary}a");
        let mut tx = store.transaction().await.expect("start transaction");
        tx.set(&boundary, Value::Integer(1), None)
            .await
            .expect("write key at the byte limit");
        assert!(matches!(
            tx.set(&oversized, Value::Integer(2), None).await,
            Err(BTreeError::Capacity {
                item: "key bytes",
                max: MAX_KEY_BYTES
            })
        ));
        tx.commit().await.expect("commit the valid write");
        assert_eq!(
            store
                .read_key(&boundary, 0)
                .await
                .expect("read admitted key"),
            Some(Value::Integer(1))
        );
        assert_eq!(
            store
                .read_key(&oversized, 0)
                .await
                .expect("read absent key"),
            None
        );
    });
}
