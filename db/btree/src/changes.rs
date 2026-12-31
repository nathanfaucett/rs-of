use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
};

use core::fmt;

use futures::{future::join_all, stream::FuturesUnordered};
use tokio::sync::watch;

use crate::CommitOrigin;

const HISTORY_COMMITS: usize = 128;
const BATCH_KEYS: usize = 128;
const BATCH_BYTES: usize = 16 * 1024;

/// Physical invalidation only; logical identities are interpreted by the store.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StorageInvalidation {
    All,
    Table(String),
    Key { table: String, key: Vec<u8> },
}

/// Unified key for both KV (table="") and SQL (table="users")
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct StorageKey {
    pub table: String,
    pub key: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChangeEvent {
    pub key: StorageKey,
    pub blob: Vec<u8>,
    pub generation: u64,
}

impl StorageKey {
    /// Create a `StorageKey` for KV (empty table).
    #[must_use]
    pub const fn kv(key: Vec<u8>) -> Self {
        Self {
            table: String::new(),
            key,
        }
    }

    /// Create a `StorageKey` for SQL (with table name).
    #[must_use]
    pub const fn sql(table: String, key: Vec<u8>) -> Self {
        Self { table, key }
    }
}

#[derive(Debug, Default)]
struct History {
    revision: u64,
    batches: VecDeque<(u64, Vec<StorageInvalidation>)>,
    local_client_revision: u64,
    local_batches: VecDeque<(u64, Vec<StorageInvalidation>)>,
    closed: bool,
}

impl History {
    const fn current_revision(&self, local_only: bool) -> u64 {
        if local_only {
            self.local_client_revision
        } else {
            self.revision
        }
    }

    const fn batches(&self, local_only: bool) -> &VecDeque<(u64, Vec<StorageInvalidation>)> {
        if local_only {
            &self.local_batches
        } else {
            &self.batches
        }
    }
}

/// Backend-owned notification of successfully committed storage mutations.
#[derive(Clone)]
pub struct ChangeSignal {
    history: watch::Sender<History>,
}

impl fmt::Debug for ChangeSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChangeSignal").finish_non_exhaustive()
    }
}

impl Default for ChangeSignal {
    fn default() -> Self {
        Self {
            history: watch::channel(History::default()).0,
        }
    }
}

impl ChangeSignal {
    /// Returns the current in-memory logical commit revision without reading history.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.logical_revision()
    }

    /// Returns the current in-memory logical commit revision (`LocalClient` and `RemoteSync`).
    #[must_use]
    pub fn logical_revision(&self) -> u64 {
        self.history.borrow().revision
    }

    /// Returns the current in-memory local-client commit revision (`LocalClient` only).
    #[must_use]
    pub fn local_client_revision(&self) -> u64 {
        self.history.borrow().local_client_revision
    }

    #[must_use]
    pub fn subscribe(&self) -> ChangeSubscription {
        let last_notified = self.history.borrow().revision;
        ChangeSubscription {
            sources: vec![Source {
                history: self.history.subscribe(),
                cursor: None,
                local_only: false,
                last_notified,
            }],
            identity: Arc::new(()),
        }
    }

    /// Resumes observation after `revision`. A revision this signal never reached, or no
    /// longer retains, selects broad reconciliation.
    #[must_use]
    pub fn subscribe_since(&self, revision: u64) -> ChangeSubscription {
        let mut subscription = self.subscribe();
        for source in &mut subscription.sources {
            source.cursor = (revision <= source.last_notified).then_some(revision);
        }
        subscription
    }

    #[must_use]
    pub fn subscribe_local_commits(&self) -> ChangeSubscription {
        let last_notified = self.history.borrow().local_client_revision;
        ChangeSubscription {
            sources: vec![Source {
                history: self.history.subscribe(),
                cursor: None,
                local_only: true,
                last_notified,
            }],
            identity: Arc::new(()),
        }
    }

    /// Closes this change stream without requiring every signal clone to drop.
    pub fn close(&self) {
        self.history.send_modify(|history| history.closed = true);
    }

    /// Unknown writes require broad comparison. Publish synchronously before writer release.
    pub fn committed(&self) {
        self.committed_with([StorageInvalidation::All]);
    }

    /// Retains at most 128 commits, each at most 128 unique keys / 16 KiB of identity bytes.
    /// Oversized commits and lagging consumers select broad reconciliation instead.
    ///
    /// # Panics
    ///
    /// Panics if the committed revision counter is exhausted.
    pub fn committed_with(&self, invalidations: impl IntoIterator<Item = StorageInvalidation>) {
        self.committed_with_origin(CommitOrigin::LocalClient, invalidations);
    }

    /// Records a committed batch tagged by origin.
    /// `LocalMetadata` commits are ignored and never advance revisions or wake subscribers.
    /// `RemoteSync` commits advance `logical_revision` only.
    /// `LocalClient` commits advance both `logical_revision` and `local_client_revision`.
    ///
    /// # Panics
    ///
    /// Panics if a committed revision counter is exhausted.
    pub fn committed_with_origin(
        &self,
        origin: CommitOrigin,
        invalidations: impl IntoIterator<Item = StorageInvalidation>,
    ) {
        if origin == CommitOrigin::LocalMetadata {
            return;
        }
        let mut unique = BTreeSet::new();
        let mut bytes = 0usize;
        let mut all = false;
        for invalidation in invalidations {
            if invalidation == StorageInvalidation::All {
                all = true;
                break;
            }
            let item_bytes = match &invalidation {
                StorageInvalidation::All => 0,
                StorageInvalidation::Table(table) => table.len(),
                StorageInvalidation::Key { table, key } => table.len() + key.len(),
            };
            if unique.insert(invalidation) {
                bytes += item_bytes;
                if unique.len() > BATCH_KEYS || bytes > BATCH_BYTES {
                    all = true;
                    break;
                }
            }
        }
        let batch = if all {
            vec![StorageInvalidation::All]
        } else if unique.is_empty() {
            return;
        } else {
            unique.into_iter().collect()
        };
        self.history.send_modify(|history| {
            history.revision = history
                .revision
                .checked_add(1)
                .expect("committed revision exhausted");
            history.batches.push_back((history.revision, batch.clone()));
            if history.batches.len() > HISTORY_COMMITS {
                history.batches.pop_front();
            }
            if origin == CommitOrigin::LocalClient {
                history.local_client_revision = history
                    .local_client_revision
                    .checked_add(1)
                    .expect("local client revision exhausted");
                history
                    .local_batches
                    .push_back((history.local_client_revision, batch));
                if history.local_batches.len() > HISTORY_COMMITS {
                    history.local_batches.pop_front();
                }
            }
        });
    }

    /// Legacy convenience: invalidation-only notifications discard event payload blobs.
    pub fn committed_with_events(&self, events: impl IntoIterator<Item = ChangeEvent>) {
        let invalidations = events
            .into_iter()
            .map(|event| StorageInvalidation::Key {
                table: event.key.table,
                key: event.key.key,
            })
            .collect::<Vec<_>>();
        self.committed_with(invalidations);
    }
}

#[derive(Debug)]
struct Source {
    history: watch::Receiver<History>,
    cursor: Option<u64>,
    local_only: bool,
    last_notified: u64,
}

async fn wait_source(source: &mut Source) -> bool {
    loop {
        let (closed, revision) = {
            let history = source.history.borrow_and_update();
            (history.closed, history.current_revision(source.local_only))
        };
        if closed {
            return false;
        }
        if revision > source.last_notified {
            source.last_notified = revision;
            return true;
        }
        if source.history.changed().await.is_err() {
            return false;
        }
    }
}

/// Selected invalidation and its opaque completion watermark. Drop on failure/cancellation;
/// only acknowledge after successful reconciliation. It owns no storage snapshot.
#[derive(Debug)]
pub struct ChangeWork {
    invalidations: Vec<StorageInvalidation>,
    revision: u64,
    revisions: Vec<(usize, u64)>,
    identity: Arc<()>,
}

impl ChangeWork {
    #[must_use]
    pub fn invalidations(&self) -> &[StorageInvalidation] {
        &self.invalidations
    }
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }
}

/// Independent bounded-history consumer. Wakeup consumption does not acknowledge work.
#[derive(Debug)]
pub struct ChangeSubscription {
    sources: Vec<Source>,
    identity: Arc<()>,
}

/// Every clone is a new consumer requiring broad initial reconciliation.
impl Clone for ChangeSubscription {
    fn clone(&self) -> Self {
        let mut subscription = Self {
            sources: self
                .sources
                .iter()
                .map(|source| Source {
                    history: source.history.clone(),
                    cursor: None,
                    local_only: source.local_only,
                    last_notified: 0,
                })
                .collect(),
            identity: Arc::new(()),
        };
        subscription.consume();
        subscription
    }
}

impl ChangeSubscription {
    #[must_use]
    pub fn merge(mut self, other: Self) -> Self {
        self.sources.extend(other.sources);
        self.identity = Arc::new(());
        self
    }

    /// Waits for a coalesced commit wakeup, without consuming change payloads.
    /// Returns false when all sources have closed.
    pub async fn changed(&mut self) -> bool {
        let mut waiting = self
            .sources
            .iter_mut()
            .filter(|source| !source.history.borrow().closed)
            .map(wait_source)
            .collect::<FuturesUnordered<_>>();
        while let Some(changed) = futures::StreamExt::next(&mut waiting).await {
            if changed {
                return true;
            }
        }
        false
    }

    #[doc(hidden)]
    pub fn consume(&mut self) {
        for source in &mut self.sources {
            let history = source.history.borrow_and_update();
            source.last_notified = history.current_revision(source.local_only);
        }
    }

    #[must_use]
    pub fn pending(&mut self) -> ChangeWork {
        let mut invalidations = BTreeSet::new();
        let mut revision = 0;
        let mut all = false;
        let mut revisions = Vec::new();
        for (source_index, source) in self.sources.iter_mut().enumerate() {
            let history = source.history.borrow_and_update();
            let current_rev = history.current_revision(source.local_only);
            source.last_notified = current_rev;
            let batches = history.batches(source.local_only);
            if let Some(current) = batches.back().map(|(revision, _)| *revision) {
                revision = revision.max(current);
                revisions.push((source_index, current));
                match source.cursor {
                    None => all = true,
                    Some(cursor) => {
                        let oldest = batches.front().map(|(revision, _)| *revision);
                        if oldest.is_some_and(|oldest| cursor < oldest.saturating_sub(1)) {
                            all = true;
                        } else {
                            for (commit, batch) in batches {
                                if *commit > cursor {
                                    for invalidation in batch {
                                        if invalidation == &StorageInvalidation::All {
                                            all = true;
                                        } else {
                                            invalidations.insert(invalidation.clone());
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                revisions.push((source_index, current_rev));
                if source.cursor.is_none() {
                    all = true;
                }
            }
            drop(history);
        }
        ChangeWork {
            invalidations: if all {
                vec![StorageInvalidation::All]
            } else {
                invalidations.into_iter().collect()
            },
            revision,
            revisions,
            identity: Arc::clone(&self.identity),
        }
    }

    #[must_use]
    pub fn select_pending(&mut self) -> ChangeWork {
        self.pending()
    }

    pub fn acknowledge(&mut self, work: &ChangeWork) -> bool {
        if !Arc::ptr_eq(&self.identity, &work.identity) {
            return false;
        }
        for &(source_index, revision) in &work.revisions {
            if let Some(source) = self.sources.get_mut(source_index) {
                source.cursor = Some(
                    source
                        .cursor
                        .map_or(revision, |cursor| cursor.max(revision)),
                );
            }
        }
        true
    }

    pub fn ack(&mut self, work: &ChangeWork) -> bool {
        self.acknowledge(work)
    }

    #[doc(hidden)]
    pub async fn closed(&self) {
        join_all(
            self.sources
                .iter()
                .map(|source| source.history.clone())
                .map(|mut history| async move {
                    let _ = history.wait_for(|history| history.closed).await;
                }),
        )
        .await;
    }
}
