use std::{
    collections::{BTreeSet, VecDeque},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

use core::fmt;

use futures::{Stream, future::join_all, stream::FuturesUnordered};
use tokio::sync::watch;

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
    closed: bool,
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
    /// Returns the current in-memory commit revision without reading history.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.history.borrow().revision
    }

    #[must_use]
    pub fn subscribe(&self) -> ChangeSubscription {
        ChangeSubscription {
            sources: vec![Source {
                history: self.history.subscribe(),
                cursor: None,
                event_cursor: 0,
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

    /// Retains at most 128 commits, each at most 128 keys / 16 KiB of identity bytes.
    /// Oversized commits and lagging consumers select broad reconciliation instead.
    ///
    /// # Panics
    ///
    /// Panics if the committed revision counter is exhausted.
    pub fn committed_with(&self, invalidations: impl IntoIterator<Item = StorageInvalidation>) {
        let mut batch = Vec::new();
        let mut bytes = 0;
        for invalidation in invalidations {
            bytes += match &invalidation {
                StorageInvalidation::All => 0,
                StorageInvalidation::Table(table) => table.len(),
                StorageInvalidation::Key { table, key } => table.len() + key.len(),
            };
            if invalidation == StorageInvalidation::All
                || batch.len() == BATCH_KEYS
                || bytes > BATCH_BYTES
            {
                batch = vec![StorageInvalidation::All];
                break;
            }
            batch.push(invalidation);
        }
        if batch.is_empty() {
            return;
        }
        batch.sort_unstable();
        batch.dedup();
        self.history.send_modify(|history| {
            history.revision = history
                .revision
                .checked_add(1)
                .expect("committed revision exhausted");
            history.batches.push_back((history.revision, batch));
            if history.batches.len() > HISTORY_COMMITS {
                history.batches.pop_front();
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
    event_cursor: usize,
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
                    event_cursor: source.event_cursor,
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

    pub const fn events(&mut self) -> EventStream<'_> {
        EventStream {
            sources: &mut self.sources,
            delivered: false,
        }
    }

    /// Waits for a coalesced commit wakeup, without consuming change payloads.
    /// Returns false when all sources have closed.
    pub async fn changed(&mut self) -> bool {
        let mut waiting = self
            .sources
            .iter_mut()
            .filter(|source| !source.history.borrow().closed)
            .map(|source| async move {
                source.history.changed().await.is_ok() && !source.history.borrow().closed
            })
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
            source.history.borrow_and_update();
            let len = source.history.borrow().batches.len();
            source.event_cursor = len;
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
            if let Some(current) = history.batches.back().map(|(revision, _)| *revision) {
                revision = revision.max(current);
                revisions.push((source_index, current));
                match source.cursor {
                    None => all = true,
                    Some(cursor) => {
                        let oldest = history.batches.front().map(|(revision, _)| *revision);
                        if oldest.is_some_and(|oldest| cursor < oldest.saturating_sub(1)) {
                            all = true;
                        } else {
                            for (commit, batch) in &history.batches {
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
                revisions.push((source_index, history.revision));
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

#[derive(Debug)]
pub struct EventStream<'a> {
    sources: &'a mut Vec<Source>,
    delivered: bool,
}

impl Stream for EventStream<'_> {
    type Item = ChangeEvent;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        for source in &mut *this.sources {
            let history = source.history.borrow_and_update();
            if source.event_cursor < history.batches.len() {
                let (_, batch) = &history.batches[source.event_cursor];
                source.event_cursor += 1;
                if let Some(invalidation) = batch.first() {
                    let (table, key) = match invalidation {
                        StorageInvalidation::All => (String::new(), Vec::new()),
                        StorageInvalidation::Table(table) => (table.clone(), Vec::new()),
                        StorageInvalidation::Key { table, key } => (table.clone(), key.clone()),
                    };
                    this.delivered = true;
                    drop(history);
                    return Poll::Ready(Some(ChangeEvent {
                        key: StorageKey { table, key },
                        blob: Vec::new(),
                        generation: 0,
                    }));
                }
            }
            drop(history);
        }
        if this.delivered {
            return Poll::Ready(None);
        }
        let mut waiting = this
            .sources
            .iter_mut()
            .map(|source| source.history.changed())
            .collect::<FuturesUnordered<_>>();
        match Pin::new(&mut waiting).poll_next(cx) {
            Poll::Ready(Some(Err(_)) | None) => Poll::Ready(None),
            Poll::Ready(Some(Ok(()))) | Poll::Pending => Poll::Pending,
        }
    }
}
