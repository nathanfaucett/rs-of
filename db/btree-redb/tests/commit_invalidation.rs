use std::sync::Arc;

use btree::{BTreeTransaction, StorageInvalidation};
use btree_redb::{Bytes, RedbDatabase};
use futures::executor::block_on;
use redb::backends::InMemoryBackend;

fn database() -> RedbDatabase {
    RedbDatabase::new(Arc::new(
        redb::Database::builder()
            .create_with_backend(InMemoryBackend::new())
            .expect("database"),
    ))
}

#[test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "transaction lifetime is intentional across the commit assertion"
)]
fn key_commit_is_selected_and_later_commit_remains_pending() {
    block_on(async {
        let db = database();
        let mut changes = db.subscribe_changes();
        let initial = changes.pending();
        assert!(changes.acknowledge(&initial));

        let tx = db.transaction().await.expect("transaction");
        tx.table::<Bytes, Bytes>("items")
            .insert(Bytes(vec![1]), Bytes(vec![2]))
            .await
            .expect("write");
        tx.commit().await.expect("commit");

        let work = changes.pending();
        assert!(work.invalidations().iter().any(|item| matches!(
            item,
            StorageInvalidation::Key { table, key } if table == "items" && key == &vec![1]
        )));
        assert!(changes.acknowledge(&work));

        let tx = db.transaction().await.expect("transaction");
        tx.table::<Bytes, Bytes>("items")
            .insert(Bytes(vec![2]), Bytes(vec![3]))
            .await
            .expect("write");
        tx.commit().await.expect("commit");

        let next = changes.pending();
        assert!(next.invalidations().iter().any(|item| matches!(
            item,
            StorageInvalidation::Key { table, key } if table == "items" && key == &vec![2]
        )));
    });
}

#[test]
#[allow(
    clippy::significant_drop_tightening,
    reason = "transaction lifetime is intentional across the commit assertion"
)]
fn net_no_op_is_not_published() {
    block_on(async {
        let db = database();
        let mut changes = db.subscribe_changes();
        let tx = db.transaction().await.expect("transaction");
        tx.table::<Bytes, Bytes>("items")
            .insert(Bytes(vec![1]), Bytes(vec![2]))
            .await
            .expect("write");
        tx.commit().await.expect("commit");
        let work = changes.pending();
        assert!(changes.acknowledge(&work));

        let tx = db.transaction().await.expect("transaction");
        tx.table::<Bytes, Bytes>("items")
            .insert(Bytes(vec![1]), Bytes(vec![2]))
            .await
            .expect("same write");
        tx.commit().await.expect("commit");
        assert_eq!(changes.pending().invalidations(), &[]);
    });
}
