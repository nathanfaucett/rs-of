use crate::changes::{ChangeSignal, StorageInvalidation};

#[tokio::test]
async fn new_subscription_requires_all_and_ack_keeps_later_commits_pending() {
    let signal = ChangeSignal::default();
    let mut changes = signal.subscribe();
    let initial = changes.pending();
    assert_eq!(initial.invalidations(), &[StorageInvalidation::All]);
    assert!(changes.acknowledge(&initial));

    signal.committed_with([StorageInvalidation::Key {
        table: "items".into(),
        key: vec![1],
    }]);
    let mut work = changes.pending();
    assert_eq!(
        work.invalidations(),
        &[StorageInvalidation::Key {
            table: "items".into(),
            key: vec![1],
        }]
    );
    let captured = work.revision();
    assert!(changes.acknowledge(&work));

    signal.committed_with([StorageInvalidation::Key {
        table: "items".into(),
        key: vec![2],
    }]);
    work = changes.pending();
    assert_eq!(work.revision(), captured + 1);
    assert_eq!(
        work.invalidations(),
        &[StorageInvalidation::Key {
            table: "items".into(),
            key: vec![2],
        }]
    );
}

#[tokio::test]
async fn ring_eviction_returns_all() {
    let signal = ChangeSignal::default();
    let mut changes = signal.subscribe();
    let first = changes.pending();
    assert!(changes.acknowledge(&first));
    for i in 0..129 {
        signal.committed_with([StorageInvalidation::Key {
            table: "items".into(),
            key: vec![u8::try_from(i).expect("ring key fits u8")],
        }]);
    }
    assert_eq!(
        changes.pending().invalidations(),
        &[StorageInvalidation::All]
    );
}

#[tokio::test]
async fn merged_sources_acknowledge_independent_revisions() {
    let left = ChangeSignal::default();
    let right = ChangeSignal::default();
    for i in 0..20 {
        left.committed_with([StorageInvalidation::Key {
            table: "left".into(),
            key: vec![i],
        }]);
    }
    right.committed_with([StorageInvalidation::Key {
        table: "right".into(),
        key: vec![1],
    }]);

    let mut changes = left.subscribe().merge(right.subscribe());
    let work = changes.pending();
    assert!(changes.acknowledge(&work));

    right.committed_with([StorageInvalidation::Key {
        table: "right".into(),
        key: vec![2],
    }]);
    assert_eq!(
        changes.pending().invalidations(),
        &[StorageInvalidation::Key {
            table: "right".into(),
            key: vec![2],
        }]
    );
}

#[tokio::test]
async fn clone_requires_all_and_pending_poll_keeps_waker() {
    let signal = ChangeSignal::default();
    let changes = signal.subscribe();
    signal.committed_with([StorageInvalidation::Key {
        table: "items".into(),
        key: vec![1],
    }]);
    let mut clone = changes.clone();
    assert_eq!(clone.pending().invalidations(), &[StorageInvalidation::All]);

    signal.committed_with([StorageInvalidation::Key {
        table: "items".into(),
        key: vec![2],
    }]);
    assert!(clone.changed().await);
}
