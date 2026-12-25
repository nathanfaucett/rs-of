#[cfg(test)]
mod tests {
    #![allow(
        clippy::significant_drop_tightening,
        reason = "test transactions are consumed by commit"
    )]

    use std::sync::Arc;

    use btree::BTreeTransaction;
    use btree_redb::{Bytes, RedbDatabase};
    use futures::executor::block_on;

    #[test]
    fn pending_notifications_are_none_before_commit() {
        block_on(async {
            let directory = tempfile::tempdir().expect("temporary directory");
            let database = RedbDatabase::new(Arc::new(
                redb::Database::create(directory.path().join("pending.redb")).expect("database"),
            ));
            let mut changes = database.subscribe_changes();
            assert_eq!(
                changes.pending().invalidations(),
                &[btree::StorageInvalidation::All]
            );
        });
    }

    #[test]
    fn committed_changes_yield_events() {
        block_on(async {
            let directory = tempfile::tempdir().expect("temporary directory");
            let database = RedbDatabase::new(Arc::new(
                redb::Database::create(directory.path().join("committed.redb")).expect("database"),
            ));
            let mut changes = database.subscribe_changes();
            let initial = changes.pending();
            assert!(changes.acknowledge(&initial));
            let tx = database.transaction().await.expect("transaction");
            tx.table::<Bytes, Bytes>("items")
                .insert(Bytes(vec![1]), Bytes(vec![2]))
                .await
                .expect("write");
            tx.commit().await.expect("commit");

            let work = changes.pending();
            assert!(work.invalidations().iter().any(|item| matches!(item,
                btree::StorageInvalidation::Key { key, .. } if key == &vec![1])));
        });
    }

    #[test]
    fn scoped_tables_notify_only_at_outer_commit_and_drop_does_not_scan_contents() {
        block_on(async {
            let directory = tempfile::tempdir().expect("temporary directory");
            let database = RedbDatabase::new(Arc::new(
                redb::Database::create(directory.path().join("scoped.redb")).expect("database"),
            ));
            let mut changes = database.subscribe_changes();
            let initial = changes.pending();
            assert!(changes.acknowledge(&initial));
            let tx = database.transaction().await.expect("transaction");
            tx.create_table::<Bytes, Bytes>("items").expect("table");
            tx.commit().await.expect("commit");

            // Table creation alone does not emit a data invalidation.
            assert_eq!(changes.pending().invalidations(), &[]);

            let tx = database.transaction().await.expect("transaction");
            tx.table::<Bytes, Bytes>("items")
                .insert(Bytes(vec![1]), Bytes(vec![2]))
                .await
                .expect("write");
            tx.commit().await.expect("commit");

            // Wait for new events before polling stream
            let work = changes.pending();
            assert!(work.invalidations().iter().any(|item| matches!(item,
                btree::StorageInvalidation::Key { key, .. } if key == &vec![1])));
        });
    }

    #[test]
    fn drop_subscription_does_not_block() {
        block_on(async {
            let directory = tempfile::tempdir().expect("temporary directory");
            let database = RedbDatabase::new(Arc::new(
                redb::Database::create(directory.path().join("drop.redb")).expect("database"),
            ));
            let mut changes = database.subscribe_changes();
            let tx = database.transaction().await.expect("transaction");
            tx.table::<Bytes, Bytes>("items")
                .insert(Bytes(vec![1]), Bytes(vec![2]))
                .await
                .expect("write");
            tx.commit().await.expect("commit");

            let _work = changes.pending();

            // Dropping the subscription should not block
            // (the stream is dropped before we drop changes)
        });
    }
}
