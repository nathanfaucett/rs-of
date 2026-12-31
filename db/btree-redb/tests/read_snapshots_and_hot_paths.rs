use std::{
    ops::Bound,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use btree::{BTreeRead, BTreeTransaction};
use btree_redb::{Bytes, RedbDatabase, SharedHost, internal};
use futures::{StreamExt, executor::block_on, pin_mut};
use redb::{ReadableDatabase, backends::InMemoryBackend};

static READ_DECODES: AtomicUsize = AtomicUsize::new(0);
static RANGE_DECODES: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug)]
struct ReadTrackedValue(Vec<u8>);

impl redb::Value for ReadTrackedValue {
    type SelfType<'a> = Self;
    type AsBytes<'a> = &'a [u8];

    fn fixed_width() -> Option<usize> {
        None
    }

    fn from_bytes<'a>(data: &'a [u8]) -> Self
    where
        Self: 'a,
    {
        READ_DECODES.fetch_add(1, Ordering::SeqCst);
        Self(data.to_vec())
    }

    fn as_bytes<'a, 'b: 'a>(value: &'a Self) -> &'a [u8]
    where
        Self: 'b,
    {
        &value.0
    }

    fn type_name() -> redb::TypeName {
        redb::TypeName::new("read-snapshot-tracked-value")
    }
}

#[derive(Debug)]
struct RangeTrackedValue(Vec<u8>);

impl redb::Value for RangeTrackedValue {
    type SelfType<'a> = Self;
    type AsBytes<'a> = &'a [u8];

    fn fixed_width() -> Option<usize> {
        None
    }

    fn from_bytes<'a>(data: &'a [u8]) -> Self
    where
        Self: 'a,
    {
        RANGE_DECODES.fetch_add(1, Ordering::SeqCst);
        Self(data.to_vec())
    }

    fn as_bytes<'a, 'b: 'a>(value: &'a Self) -> &'a [u8]
    where
        Self: 'b,
    {
        &value.0
    }

    fn type_name() -> redb::TypeName {
        redb::TypeName::new("lazy-range-tracked-value")
    }
}

fn memory_db() -> (Arc<redb::Database>, RedbDatabase) {
    let raw = Arc::new(
        redb::Database::builder()
            .create_with_backend(InMemoryBackend::new())
            .expect("in-memory redb"),
    );
    let database = RedbDatabase::new(Arc::clone(&raw));
    (raw, database)
}

#[test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "reader snapshot intentionally stays open across writer commit"
)]
fn read_transaction_runs_concurrently_with_committed_writer_and_preserves_snapshot() {
    block_on(async {
        let (raw, database) = memory_db();

        let seed = database.transaction().await.expect("seed transaction");
        seed.table::<u64, String>("items")
            .insert(1, "v1".to_owned())
            .await
            .expect("seed item");
        seed.commit().await.expect("seed commit");

        let reader = database.read_transaction().expect("open read snapshot");
        let writer = database
            .transaction()
            .await
            .expect("writer opens while reader is active");
        writer
            .table::<u64, String>("items")
            .insert(1, "v2".to_owned())
            .await
            .expect("overwrite item");
        writer
            .table::<u64, String>("items")
            .insert(2, "v2".to_owned())
            .await
            .expect("insert second item");
        writer
            .commit()
            .await
            .expect("writer commits while reader stays open");

        assert_eq!(
            reader
                .table::<u64, String>("items")
                .get(&1)
                .await
                .expect("read v1"),
            Some("v1".to_owned())
        );
        assert_eq!(
            reader
                .table::<u64, String>("items")
                .get(&2)
                .await
                .expect("missing in old snapshot"),
            None
        );
        assert_eq!(
            reader
                .table::<u64, String>("missing")
                .get(&1)
                .await
                .expect("missing table get"),
            None
        );
        let missing_entries = reader
            .table::<u64, String>("missing")
            .range(..)
            .collect::<Vec<_>>()
            .await;
        assert!(missing_entries.is_empty());
        assert_eq!(
            raw.begin_read()
                .expect("raw read")
                .list_tables()
                .expect("list tables")
                .count(),
            1
        );

        let fresh = database.read_transaction().expect("fresh read snapshot");
        assert_eq!(
            fresh
                .table::<u64, String>("items")
                .get(&1)
                .await
                .expect("read v2"),
            Some("v2".to_owned())
        );
        assert_eq!(
            fresh
                .table::<u64, String>("items")
                .get(&2)
                .await
                .expect("read inserted item"),
            Some("v2".to_owned())
        );

        let big = database.transaction().await.expect("seed large row");
        big.table::<u64, ReadTrackedValue>("large")
            .insert(1, ReadTrackedValue(vec![7; 64 * 1024]))
            .await
            .expect("insert large");
        big.commit().await.expect("commit large");

        let mut bounded = database.read_transaction().expect("bounded read");
        bounded.set_read_limits(10, 256).expect("configure limits");
        READ_DECODES.store(0, Ordering::SeqCst);
        bounded
            .table::<u64, ReadTrackedValue>("large")
            .get(&1)
            .await
            .expect_err("oversized read rejected");
        assert_eq!(READ_DECODES.load(Ordering::SeqCst), 0);
        assert!(bounded.read_limit_exceeded());
    });
}

async fn assert_first_lazy<T>(table: T, expected_key: u64, expected_len: usize)
where
    T: BTreeRead<u64, RangeTrackedValue>,
{
    let stream = table.range(..);
    pin_mut!(stream);
    let (key, value) = stream
        .next()
        .await
        .expect("first item")
        .expect("within budget");
    assert_eq!(key, expected_key);
    assert_eq!(value.0.len(), expected_len);
}

#[test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "transactions stay live across single-item lazy range polling"
)]
fn range_streams_lazily_without_eager_full_table_collection() {
    block_on(async {
        let (_, database) = memory_db();
        let seed = database.transaction().await.expect("seed transaction");
        let mut table = seed.table::<u64, RangeTrackedValue>("items");
        table
            .insert(1, RangeTrackedValue(vec![1; 8]))
            .await
            .expect("insert small");
        for key in 2u64..=50u64 {
            table
                .insert(key, RangeTrackedValue(vec![2; 16 * 1024]))
                .await
                .expect("insert large");
        }
        table.commit().await.expect("scoped commit");
        seed.commit().await.expect("seed commit");

        let mut reader = database.read_transaction().expect("read snapshot");
        reader.set_read_limits(2, 256).expect("read budget");
        RANGE_DECODES.store(0, Ordering::SeqCst);
        assert_first_lazy(reader.table::<u64, RangeTrackedValue>("items"), 1, 8).await;
        assert_eq!(RANGE_DECODES.load(Ordering::SeqCst), 1);
        assert!(!reader.read_limit_exceeded());

        let mut untouched_writer = database.transaction().await.expect("untouched writer");
        untouched_writer
            .set_read_limits(2, 256)
            .expect("read budget");
        RANGE_DECODES.store(0, Ordering::SeqCst);
        assert_first_lazy(
            untouched_writer.table::<u64, RangeTrackedValue>("items"),
            1,
            8,
        )
        .await;
        assert_eq!(RANGE_DECODES.load(Ordering::SeqCst), 1);
        assert!(!untouched_writer.read_limit_exceeded());
        untouched_writer.rollback().expect("rollback");

        let mut dirty_writer = database.transaction().await.expect("dirty writer");
        dirty_writer
            .table::<u64, RangeTrackedValue>("items")
            .insert(0, RangeTrackedValue(vec![9; 4]))
            .await
            .expect("dirty insert");
        dirty_writer.set_read_limits(2, 256).expect("read budget");
        RANGE_DECODES.store(0, Ordering::SeqCst);
        assert_first_lazy(dirty_writer.table::<u64, RangeTrackedValue>("items"), 0, 4).await;
        assert_eq!(RANGE_DECODES.load(Ordering::SeqCst), 1);
        assert!(!dirty_writer.read_limit_exceeded());
        dirty_writer.rollback().expect("rollback");

        let host = SharedHost::in_memory().expect("shared host");
        let namespace = internal::namespace(&host, "lazy").expect("namespace");
        let shared = namespace.database();
        let shared_seed = shared.transaction().await.expect("shared seed");
        shared_seed
            .table::<u64, RangeTrackedValue>("items")
            .insert(1, RangeTrackedValue(vec![1; 8]))
            .await
            .expect("shared small");
        for key in 2u64..=50u64 {
            shared_seed
                .table::<u64, RangeTrackedValue>("items")
                .insert(key, RangeTrackedValue(vec![2; 16 * 1024]))
                .await
                .expect("shared large");
        }
        shared_seed.commit().await.expect("shared seed commit");

        let mut shared_tx = shared.transaction().await.expect("shared writer");
        shared_tx.set_read_limits(2, 256).expect("read budget");
        RANGE_DECODES.store(0, Ordering::SeqCst);
        assert_first_lazy(shared_tx.table::<u64, RangeTrackedValue>("items"), 1, 8).await;
        assert_eq!(RANGE_DECODES.load(Ordering::SeqCst), 1);
        assert!(!shared_tx.read_limit_exceeded());
        shared_tx.rollback().expect("rollback");
    });
}

#[test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "transaction stays live across overlay range scan"
)]
fn shared_write_overlay_range_uses_key_comparator_and_skips_out_of_range_writes() {
    block_on(async {
        let host = SharedHost::in_memory().expect("shared host");
        let namespace = internal::namespace(&host, "overlay").expect("namespace");
        let database = namespace.database();

        let seed = database.transaction().await.expect("seed");
        for key in [1u64, 256u64, 512u64, 1024u64] {
            seed.table::<u64, Bytes>("nums")
                .insert(key, Bytes(vec![1; 4]))
                .await
                .expect("seed num");
        }
        seed.commit().await.expect("seed commit");

        let mut tx = database.transaction().await.expect("overlay tx");
        tx.table::<u64, Bytes>("nums")
            .insert(2u64, Bytes(vec![2; 4]))
            .await
            .expect("insert 2");
        tx.table::<u64, Bytes>("nums")
            .insert(255u64, Bytes(vec![2; 4]))
            .await
            .expect("insert 255");
        tx.table::<u64, Bytes>("nums")
            .insert(257u64, Bytes(vec![2; 4]))
            .await
            .expect("insert 257");
        tx.table::<u64, Bytes>("nums")
            .remove(&256u64)
            .await
            .expect("remove 256");
        for key in 10_000u64..10_500u64 {
            tx.table::<u64, Bytes>("nums")
                .insert(key, Bytes(vec![3; 4096]))
                .await
                .expect("insert out-of-range large write");
        }

        tx.set_read_limits(10, 512).expect("budget");
        let keys = tx
            .table::<u64, Bytes>("nums")
            .range(100u64..=300u64)
            .map(|entry| entry.expect("in-range entry").0)
            .collect::<Vec<_>>()
            .await;
        assert_eq!(keys, vec![255u64, 257u64]);
        let empty = tx
            .table::<u64, Bytes>("nums")
            .range((Bound::Excluded(255u64), Bound::Included(255u64)))
            .collect::<Vec<_>>()
            .await;
        assert!(empty.is_empty());
        tx.rollback().expect("rollback");
    });
}

#[test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "transaction stays open for create and drop"
)]
fn shared_namespace_has_table_and_same_tx_create_drop_invalidation() {
    block_on(async {
        let host = SharedHost::in_memory().expect("shared host");
        let namespace = internal::namespace(&host, "tables").expect("namespace");
        assert!(!namespace.has_table("items").expect("absent before create"));
        let shared = namespace.database();
        let tx = shared.transaction().await.expect("shared tx");
        tx.table::<Bytes, Bytes>(namespace.table("items"))
            .insert(Bytes(vec![1]), Bytes(vec![2]))
            .await
            .expect("insert");
        tx.commit().await.expect("commit");
        assert!(namespace.has_table("items").expect("present after commit"));
        namespace.remove_table("items").await.expect("remove");
        assert!(!namespace.has_table("items").expect("absent after remove"));

        let mut shared_changes = shared.subscribe_changes();
        let shared_initial = shared_changes.pending();
        assert!(shared_changes.acknowledge(&shared_initial));
        let tx = shared.transaction().await.expect("shared ephemeral tx");
        tx.create_table::<Bytes, Bytes>(&namespace.table("ephemeral"))
            .expect("create shared ephemeral");
        assert!(
            tx.drop_table::<Bytes, Bytes>(&namespace.table("ephemeral"))
                .expect("drop shared ephemeral")
        );
        tx.commit().await.expect("commit shared ephemeral");
        assert_eq!(shared_changes.pending().invalidations(), &[]);

        let (_, dedicated) = memory_db();
        let mut changes = dedicated.subscribe_changes();
        let initial = changes.pending();
        assert!(changes.acknowledge(&initial));
        let tx = dedicated.transaction().await.expect("dedicated tx");
        tx.create_table::<Bytes, Bytes>("ephemeral")
            .expect("create ephemeral");
        assert!(
            tx.drop_table::<Bytes, Bytes>("ephemeral")
                .expect("drop ephemeral")
        );
        tx.commit().await.expect("commit ephemeral");
        assert_eq!(changes.pending().invalidations(), &[]);
    });
}
