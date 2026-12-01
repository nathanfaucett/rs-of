use btree::ChangeEvent;
use futures::Stream;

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
    /// Returns a stream of committed changes with their incremental blobs.
    /// Each event is delivered exactly once per subscription in generation order.
    pub fn events(&mut self) -> impl Stream<Item = ChangeEvent> + '_ {
        self.changes.events()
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
