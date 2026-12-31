use btree::{ChangeWork, StorageInvalidation};

/// Committed-change observation for caller-owned synchronization.
///
/// Construct before starting reconciliation. This subscription alone does not retain storage.
/// Cloning starts observing at the current committed state, like a new subscription.
#[derive(Clone, Debug)]
pub struct ChangeSubscription {
    changes: btree::ChangeSubscription,
}

impl From<btree::ChangeSubscription> for ChangeSubscription {
    fn from(changes: btree::ChangeSubscription) -> Self {
        Self { changes }
    }
}

impl ChangeSubscription {
    pub async fn changed(&mut self) -> bool {
        self.changes.changed().await
    }

    #[must_use]
    pub fn pending(&mut self) -> ChangeWork {
        self.changes.pending()
    }

    pub fn acknowledge(&mut self, work: &ChangeWork) -> bool {
        self.changes.acknowledge(work)
    }

    #[must_use]
    pub fn invalidations(&mut self) -> Vec<StorageInvalidation> {
        self.pending().invalidations().to_vec()
    }

    /// Combine stores into one lifecycle. Changes to either schedule one shared pass.
    /// The subscription closes only after all combined backends close.
    #[must_use]
    pub fn merge(self, other: Self) -> Self {
        Self {
            changes: self.changes.merge(other.changes),
        }
    }

    #[doc(hidden)]
    pub async fn closed(&self) {
        self.changes.closed().await;
    }
}

#[cfg(test)]
mod tests {
    use btree::{ChangeSignal, StorageInvalidation};
    use futures::executor::block_on;

    use super::ChangeSubscription;

    #[test]
    fn subscription_tracks_changes_across_ring_wraparound_overflow_and_merge() {
        block_on(async {
            let left = ChangeSignal::default();
            let right = ChangeSignal::default();
            let mut subscription = ChangeSubscription::from(left.subscribe())
                .merge(ChangeSubscription::from(right.subscribe()));
            let initial = subscription.pending();
            assert_eq!(initial.invalidations(), &[StorageInvalidation::All]);
            assert!(subscription.acknowledge(&initial));

            for batch in 0u16..4 {
                let mut expected = Vec::with_capacity(40);
                for offset in 0u16..40 {
                    let key = (batch * 40 + offset).to_be_bytes().to_vec();
                    let signal = if offset % 2 == 0 { &left } else { &right };
                    let item = StorageInvalidation::Key {
                        table: "items".into(),
                        key,
                    };
                    signal.committed_with([item.clone()]);
                    expected.push(item);
                }
                assert!(subscription.changed().await);
                let work = subscription.pending();
                assert_eq!(work.invalidations(), expected.as_slice());
                assert!(subscription.acknowledge(&work));
            }

            for i in 0u16..130 {
                left.committed_with([StorageInvalidation::Key {
                    table: "items".into(),
                    key: i.to_be_bytes().to_vec(),
                }]);
            }
            assert_eq!(subscription.invalidations(), vec![StorageInvalidation::All]);
            let overflow = subscription.pending();
            assert!(subscription.acknowledge(&overflow));

            let key = StorageInvalidation::Key {
                table: "items".into(),
                key: 500u16.to_be_bytes().to_vec(),
            };
            right.committed_with([key.clone()]);
            assert!(subscription.changed().await);
            assert_eq!(subscription.pending().invalidations(), &[key]);
        });
    }
}
