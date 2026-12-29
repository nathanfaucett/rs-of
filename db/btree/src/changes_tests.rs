use std::slice::from_ref;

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

#[tokio::test]
async fn pending_and_acknowledge_preserve_selective_invalidations_across_ring_wraparound_and_recover_after_overflow()
 {
    let signal = ChangeSignal::default();
    let mut changes = signal.subscribe();
    let initial = changes.pending();
    assert_eq!(initial.invalidations(), &[StorageInvalidation::All]);
    assert!(changes.acknowledge(&initial));

    for batch in 0u16..6 {
        let mut expected = Vec::with_capacity(50);
        for offset in 0u16..50 {
            let key = (batch * 50 + offset).to_be_bytes().to_vec();
            let invalidation = StorageInvalidation::Key {
                table: "items".into(),
                key,
            };
            signal.committed_with([invalidation.clone()]);
            expected.push(invalidation);
        }
        assert!(changes.changed().await);
        let work = changes.pending();
        assert_eq!(work.invalidations(), expected.as_slice());
        assert!(changes.acknowledge(&work));
    }

    for i in 0u16..130 {
        signal.committed_with([StorageInvalidation::Key {
            table: "items".into(),
            key: i.to_be_bytes().to_vec(),
        }]);
    }
    let overflow = changes.pending();
    assert_eq!(overflow.invalidations(), &[StorageInvalidation::All]);
    assert!(changes.acknowledge(&overflow));

    let recovered_key = StorageInvalidation::Key {
        table: "items".into(),
        key: 999u16.to_be_bytes().to_vec(),
    };
    signal.committed_with([recovered_key.clone()]);
    assert!(changes.changed().await);
    let recovered = changes.pending();
    assert_eq!(recovered.invalidations(), &[recovered_key]);
    assert!(changes.acknowledge(&recovered));
}

#[tokio::test]
async fn origin_filtering_isolates_local_metadata_remote_sync_and_local_client() {
    use futures::FutureExt;

    use crate::CommitOrigin;

    let signal = ChangeSignal::default();
    let mut all_sub = signal.subscribe();
    let mut local_sub = signal.subscribe_local_commits();
    let init_all = all_sub.pending();
    let init_local = local_sub.pending();
    assert!(all_sub.acknowledge(&init_all));
    assert!(local_sub.acknowledge(&init_local));

    let meta_key = StorageInvalidation::Key {
        table: "ofdb:local:publish-receipts".into(),
        key: vec![1],
    };
    signal.committed_with_origin(CommitOrigin::LocalMetadata, [meta_key]);
    assert_eq!(signal.logical_revision(), 0);
    assert_eq!(signal.local_client_revision(), 0);
    assert_eq!(all_sub.pending().invalidations(), &[]);
    assert_eq!(local_sub.pending().invalidations(), &[]);
    assert!(all_sub.changed().now_or_never().is_none());
    assert!(local_sub.changed().now_or_never().is_none());

    let remote_key = StorageInvalidation::Key {
        table: "items".into(),
        key: vec![2],
    };
    signal.committed_with_origin(CommitOrigin::RemoteSync, [remote_key.clone()]);
    assert_eq!(signal.logical_revision(), 1);
    assert_eq!(signal.local_client_revision(), 0);
    assert!(local_sub.changed().now_or_never().is_none());
    assert!(all_sub.changed().await);
    let remote_work = all_sub.pending();
    assert_eq!(remote_work.invalidations(), &[remote_key]);
    assert!(all_sub.acknowledge(&remote_work));
    assert_eq!(local_sub.pending().invalidations(), &[]);

    let local_key = StorageInvalidation::Key {
        table: "items".into(),
        key: vec![3],
    };
    signal.committed_with_origin(CommitOrigin::LocalClient, [local_key.clone()]);
    assert_eq!(signal.logical_revision(), 2);
    assert_eq!(signal.local_client_revision(), 1);
    assert!(all_sub.changed().await);
    assert!(local_sub.changed().await);
    let local_all_work = all_sub.pending();
    let local_only_work = local_sub.pending();
    assert_eq!(local_all_work.invalidations(), from_ref(&local_key));
    assert_eq!(local_only_work.invalidations(), &[local_key]);
    assert!(all_sub.acknowledge(&local_all_work));
    assert!(local_sub.acknowledge(&local_only_work));
}

#[tokio::test]
async fn deduplicates_keys_before_batch_key_budget_escalation() {
    let signal = ChangeSignal::default();
    let mut sub = signal.subscribe();
    let init = sub.pending();
    assert!(sub.acknowledge(&init));

    let items = (0..100u8).flat_map(|id| {
        let item = StorageInvalidation::Key {
            table: "items".into(),
            key: vec![id; 16],
        };
        [item.clone(), item.clone(), item]
    });
    signal.committed_with(items);
    let work = sub.pending();
    assert_eq!(work.invalidations().len(), 100);
    assert!(
        work.invalidations()
            .iter()
            .all(|item| matches!(item, StorageInvalidation::Key { .. }))
    );
}
