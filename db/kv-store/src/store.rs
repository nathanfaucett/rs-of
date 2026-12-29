use core::fmt;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ops::{Bound, Range},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use automerge::{ActorId, AutoCommit, ChangeHash, ROOT, ReadDoc};
use btree::{
    BTree, BTreeError, BTreeRead, BTreeResult, BTreeTransaction, ChangeSignal, StorageInvalidation,
};
use btree_automerge::{
    AutomergeBTreeTransaction, AutomergeChangeStore, DocumentChangeKey, ThresholdPolicy,
    hash_heads, reconstruct_document_values,
};
use futures::{StreamExt, pin_mut};
use uuid::Uuid;

use value::Value;

use crate::{
    ChangeApply, ChangeSummary, KvHistory, KvHistoryInventory, NativeChange, decode_document_id,
    encode_document_id,
    value_document::{new_document, read_document, write_live, write_tombstone},
};

pub type TimestampProvider = fn() -> uuid::Timestamp;

/// A generation change also invalidates latest-generation selection for its key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KvInvalidation {
    All,
    Generation { key: String, generation: Uuid },
}

#[derive(Clone)]
pub struct KvStore<B>
where
    B: BTree<Vec<u8>, Vec<u8>>,
{
    inner: B,
    timestamp_provider: TimestampProvider,
    actor_prefix: [u8; 16],
    actor_seq: Arc<AtomicU64>,
    change_signal: ChangeSignal,
}

impl<B> fmt::Debug for KvStore<B>
where
    B: BTree<Vec<u8>, Vec<u8>> + fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KvStore")
            .field("inner", &self.inner)
            .field("timestamp_provider", &self.timestamp_provider)
            .field("change_signal", &self.change_signal)
            .finish_non_exhaustive()
    }
}

impl<B> KvStore<B>
where
    B: BTree<Vec<u8>, Vec<u8>>,
{
    pub fn new(inner: B, timestamp_provider: TimestampProvider) -> Self {
        Self {
            inner,
            timestamp_provider,
            actor_prefix: *Uuid::new_v7(timestamp_provider()).as_bytes(),
            actor_seq: Arc::new(AtomicU64::new(0)),
            change_signal: ChangeSignal::default(),
        }
    }

    fn next_actor(&self) -> ActorId {
        let mut bytes = [0u8; 24];
        bytes[..16].copy_from_slice(&self.actor_prefix);
        bytes[16..].copy_from_slice(&self.actor_seq.fetch_add(1, Ordering::Relaxed).to_be_bytes());
        ActorId::from(bytes.as_slice())
    }

    pub const fn change_signal(&self) -> &ChangeSignal {
        &self.change_signal
    }

    /// Interpret work from this backend's subscription using its physical table name.
    /// Unknown tables/keys and gaps require full comparison, never skipped work.
    #[allow(
        clippy::unused_self,
        reason = "the backend instance anchors subscription interpretation"
    )]
    pub fn committed_invalidations(
        &self,
        storage_table: &str,
        work: &btree::ChangeWork,
    ) -> Vec<KvInvalidation> {
        let mut result = BTreeSet::new();
        for invalidation in work.invalidations() {
            let btree::StorageInvalidation::Key { table, key } = invalidation else {
                return vec![KvInvalidation::All];
            };
            if table != storage_table {
                return vec![KvInvalidation::All];
            }
            let decoded = decode_document_id(key);
            let Ok((key, generation)) = decoded else {
                return vec![KvInvalidation::All];
            };
            result.insert(KvInvalidation::Generation { key, generation });
        }
        result.into_iter().collect()
    }

    /// Reads a single key without opening a write transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn read_key(&self, key: &str, now: i64) -> BTreeResult<Option<Value>> {
        let changes = AutomergeChangeStore::new(&self.inner);
        let documents =
            reconstruct_document_values(changes.range(DocumentChangeKey::map_document_id_range((
                Bound::Included(lower_id(key)),
                Bound::Included(upper_id(key)),
            ))));
        pin_mut!(documents);
        let mut value = None;
        while let Some(document) = documents.next().await {
            let (id, document) = document?;
            decode_document_id(&id)?;
            value = visible_value(&document, now)?;
        }
        Ok(value)
    }

    /// Visits up to `limit` logical keys after the continuation, including tombstones.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn read_page(
        &self,
        after: Option<&str>,
        limit: usize,
        now: i64,
    ) -> BTreeResult<Vec<(String, Option<Value>)>> {
        let start = after.map_or(Bound::Unbounded, |key| Bound::Excluded(upper_id(key)));
        let changes = AutomergeChangeStore::new(&self.inner);
        let documents = reconstruct_document_values(changes.range(
            DocumentChangeKey::map_document_id_range((start, Bound::Unbounded)),
        ));
        pin_mut!(documents);
        let mut page: Vec<(String, Option<Value>)> = Vec::new();
        while let Some(document) = documents.next().await {
            let (id, document) = document?;
            let (key, _) = decode_document_id(&id)?;
            if let Some((previous, value)) = page.last_mut()
                && key == *previous
            {
                *value = visible_value(&document, now)?;
                continue;
            }
            if page.len() == limit {
                break;
            }
            page.push((key, visible_value(&document, now)?));
        }
        Ok(page)
    }

    /// Starts a KV transaction.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend cannot begin a transaction.
    pub async fn transaction(&self) -> BTreeResult<KvTransaction<B::Transaction>> {
        self.transaction_with(|_| Ok(())).await
    }

    /// Starts a KV transaction with caller-supplied backend limits.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend cannot begin or configure the transaction.
    pub async fn transaction_with(
        &self,
        configure: impl FnOnce(&mut B::Transaction) -> BTreeResult<()>,
    ) -> BTreeResult<KvTransaction<B::Transaction>> {
        let mut inner = self.inner.transaction().await?;
        configure(&mut inner)?;
        Ok(KvTransaction {
            inner: AutomergeBTreeTransaction::new(
                AutomergeChangeStore::new(inner),
                self.next_actor(),
                ThresholdPolicy::default(),
            ),
            timestamp_provider: self.timestamp_provider,
            change_signal: self.change_signal.clone(),
            modified_keys: BTreeSet::new(),
        })
    }
}

pub struct KvTransaction<T>
where
    T: BTreeTransaction<Vec<u8>, Vec<u8>>,
{
    inner: AutomergeBTreeTransaction<AutomergeChangeStore<T>>,
    timestamp_provider: TimestampProvider,
    change_signal: ChangeSignal,
    modified_keys: BTreeSet<Vec<u8>>,
}

impl<T> fmt::Debug for KvTransaction<T>
where
    T: BTreeTransaction<Vec<u8>, Vec<u8>> + fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KvTransaction")
            .field("inner", &"AutomergeBTreeTransaction")
            .field("timestamp_provider", &self.timestamp_provider)
            .field("change_signal", &self.change_signal)
            .field("modified_keys", &self.modified_keys)
            .finish()
    }
}

impl<T> KvTransaction<T>
where
    T: BTreeTransaction<Vec<u8>, Vec<u8>>,
{
    /// Gets the latest visible value for a key.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn get(&self, key: &str, now: i64) -> BTreeResult<Option<Value>> {
        let Some((_, document)) = self.latest(key).await? else {
            return Ok(None);
        };
        visible_value(&document, now)
    }

    /// Returns the resulting live value without applying expiry, for owner validation.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn candidate(&self, key: &str) -> BTreeResult<Option<Value>> {
        let Some((_, document)) = self.latest(key).await? else {
            return Ok(None);
        };
        let state = read_document(&document)?;
        Ok(if state.tombstone { None } else { state.value })
    }

    /// Scans a key range for visible values.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn scan(&self, range: Range<String>, now: i64) -> BTreeResult<Vec<(String, Value)>> {
        if range.start >= range.end {
            return Ok(Vec::new());
        }
        self.scan_bounds(
            (
                Bound::Included(lower_id(&range.start)),
                Bound::Excluded(logical_prefix(&range.end)),
            ),
            now,
        )
        .await
    }

    /// Scans visible values whose keys start with a prefix.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn scan_prefix(&self, prefix: &str, now: i64) -> BTreeResult<Vec<(String, Value)>> {
        let start = encoded_key_prefix(prefix);
        let end = prefix_end(start.clone());
        let bounds = match end {
            Some(end) => (Bound::Included(start), Bound::Excluded(end)),
            None => (Bound::Included(start), Bound::Unbounded),
        };
        self.scan_bounds(bounds, now).await
    }

    async fn scan_bounds(
        &self,
        bounds: (Bound<Vec<u8>>, Bound<Vec<u8>>),
        now: i64,
    ) -> BTreeResult<Vec<(String, Value)>> {
        let latest = self
            .latest_documents(bounds, usize::MAX)
            .await?
            .expect("an unlimited scan cannot exceed usize::MAX");
        latest
            .into_iter()
            .try_fold(Vec::new(), |mut visible, (key, document)| {
                let state = read_document(&document)?;
                if !state.tombstone && state.expires_at.is_none_or(|expiry| now < expiry) {
                    visible.push((key, state.value.ok_or(BTreeError::InvalidDocument)?));
                }
                Ok(visible)
            })
    }

    /// Scans every visible value.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn scan_all(&self, now: i64) -> BTreeResult<Vec<(String, Value)>> {
        self.scan_bounds((Bound::Unbounded, Bound::Unbounded), now)
            .await
    }

    /// Lists visible keys, or returns None if the scan exceeds its generation budget.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn scan_keys_bounded(
        &self,
        now: i64,
        max_generations: usize,
    ) -> BTreeResult<Option<Vec<String>>> {
        let Some(latest) = self
            .latest_documents((Bound::Unbounded, Bound::Unbounded), max_generations)
            .await?
        else {
            return Ok(None);
        };
        let mut keys = Vec::new();
        for (key, document) in latest {
            let state = read_document(&document)?;
            if !state.tombstone && state.expires_at.is_none_or(|expiry| now < expiry) {
                keys.push(key);
            }
        }
        Ok(Some(keys))
    }

    async fn latest_documents(
        &self,
        bounds: (Bound<Vec<u8>>, Bound<Vec<u8>>),
        max_generations: usize,
    ) -> BTreeResult<Option<BTreeMap<String, AutoCommit>>> {
        let documents = self.inner.range(bounds);
        pin_mut!(documents);
        let mut remaining = max_generations;
        let mut latest = BTreeMap::new();
        while let Some(item) = documents.next().await {
            let (id, document) = item?;
            let Some(next) = remaining.checked_sub(1) else {
                return Ok(None);
            };
            remaining = next;
            let (key, _) = decode_document_id(&id)?;
            latest.insert(key, document);
        }
        Ok(Some(latest))
    }

    /// Sets a value with an optional expiry.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid generations, storage failure, or document encoding failure.
    pub async fn set(
        &mut self,
        key: &str,
        value: Value,
        expires_at: Option<i64>,
    ) -> BTreeResult<()> {
        let latest = self.latest(key).await?;
        let id = if let Some((id, document)) = latest {
            let state = read_document(&document)?;
            if !state.tombstone {
                self.modified_keys.insert(id.clone());
                self.inner
                    .update(id, move |doc| write_live(doc, value, expires_at))
                    .await?;
                return Ok(());
            }
            let next = Uuid::new_v7((self.timestamp_provider)());
            validate_generation(next)?;
            let (_, previous) = decode_document_id(&id)?;
            if next <= previous {
                return Err(BTreeError::custom(
                    "Generated UUIDv7 does not exceed the current generation",
                ));
            }
            self.remove_key_generations(key).await?;
            next
        } else {
            let next = Uuid::new_v7((self.timestamp_provider)());
            validate_generation(next)?;
            next
        };
        let document_id = encode_document_id(key, id);
        self.inner
            .insert(document_id.clone(), new_document(value, expires_at)?)
            .await?;
        self.modified_keys.insert(document_id);
        Ok(())
    }

    /// Deletes a key by writing a tombstone.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document failure.
    pub async fn delete(&mut self, key: &str) -> BTreeResult<()> {
        let Some((id, document)) = self.latest(key).await? else {
            return Ok(());
        };
        if read_document(&document)?.tombstone {
            return Ok(());
        }
        self.modified_keys.insert(id.clone());
        self.inner.update(id, write_tombstone).await?;
        Ok(())
    }

    /// Inspect only the latest generation of this logical key, without saving a snapshot.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn history(&self, key: &str) -> BTreeResult<Option<KvHistory>> {
        self.latest(key)
            .await?
            .map(|(id, document)| history_parts(id, document))
            .transpose()
    }

    /// Checks whether a generation contains the requested native changes.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid identifiers or storage failure.
    pub async fn contains_changes(
        &self,
        key: &str,
        generation: Uuid,
        hashes: &[[u8; 32]],
    ) -> BTreeResult<bool> {
        let Some((id, document)) = self.latest(key).await? else {
            return Ok(false);
        };
        let (_, current_generation) = decode_document_id(&id)?;
        Ok(current_generation > generation
            || (current_generation == generation
                && hashes
                    .iter()
                    .all(|hash| document.get_change_by_hash(&ChangeHash(*hash)).is_some())))
    }

    /// Returns histories for the latest generation of every key.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn histories(&self) -> BTreeResult<Vec<KvHistory>> {
        let documents = self.inner.range(..);
        pin_mut!(documents);
        let mut latest = BTreeMap::new();
        while let Some(item) = documents.next().await {
            let (id, document) = item?;
            let (key, _) = decode_document_id(&id)?;
            latest.insert(key, history_parts(id, document));
        }
        latest.into_values().collect()
    }

    /// Returns the latest key inventories without decoding values or allocating dependencies.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid identifiers or storage failure.
    pub async fn inventories(
        &self,
        keys: Option<&[String]>,
    ) -> BTreeResult<Vec<KvHistoryInventory>> {
        if let Some(keys) = keys {
            let mut inventories = Vec::new();
            for key in keys {
                if let Some((id, document)) = self.latest(key).await? {
                    inventories.push(history_inventory(id, document));
                }
            }
            return Ok(inventories);
        }
        let documents = self.inner.range(..);
        pin_mut!(documents);
        let mut latest = BTreeMap::new();
        while let Some(item) = documents.next().await {
            let (id, document) = item?;
            let (key, _) = decode_document_id(&id)?;
            latest.insert(key, history_inventory(id, document));
        }
        Ok(latest.into_values().collect())
    }

    /// Export native changes even when their only physical representation is a snapshot.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid identifiers, storage failure, or document decoding failure.
    pub async fn export_changes(
        &self,
        id: &[u8],
        known: &[[u8; 32]],
    ) -> BTreeResult<Vec<NativeChange>> {
        decode_document_id(id)?;
        let Some(mut document) = self.inner.get(&id.to_vec()).await? else {
            return Ok(Vec::new());
        };
        read_document(&document)?;
        let known = known.iter().collect::<BTreeSet<_>>();
        Ok(document
            .get_changes(&[])
            .into_iter()
            .filter(|change| !known.contains(&change.hash().0))
            .map(|change| NativeChange {
                hash: change.hash().0,
                deps: change.deps().iter().map(|hash| hash.0).collect(),
                payload: change.raw_bytes().to_vec(),
            })
            .collect())
    }

    /// Validate the entire candidate before writing. A gap leaves this transaction untouched.
    /// Other operation errors still require caller rollback of the enclosing batch.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid changes, missing history, storage failure, or invalid documents.
    pub async fn import_changes(
        &mut self,
        id: &[u8],
        changes: &[NativeChange],
    ) -> BTreeResult<ChangeApply> {
        let (key, generation) = decode_document_id(id)?;
        let parsed = changes
            .iter()
            .map(|claimed| {
                let change = automerge::Change::from_bytes(claimed.payload.clone())
                    .map_err(BTreeError::custom)?;
                if change.hash().0 != claimed.hash
                    || change.deps().iter().map(|hash| hash.0).collect::<Vec<_>>() != claimed.deps
                {
                    return Err(BTreeError::InvalidDocument);
                }
                Ok(change)
            })
            .collect::<BTreeResult<Vec<_>>>()?;
        let current = self.latest(&key).await?;
        let (mut document, previous_heads, replace_generation) = match current {
            Some((current_id, document)) => {
                let (_, current_generation) = decode_document_id(&current_id)?;
                if generation < current_generation {
                    return Ok(ChangeApply::Applied);
                }
                if generation == current_generation {
                    let mut document_for_heads = document.clone();
                    let heads = head_hashes(&mut document_for_heads);
                    (document, Some(heads), false)
                } else {
                    (AutoCommit::new(), None, true)
                }
            }
            None => (AutoCommit::new(), None, false),
        };
        if replace_generation {
            self.remove_key_generations(&key).await?;
        }
        let mut available = document
            .get_changes(&[])
            .into_iter()
            .map(|change| change.hash())
            .collect::<BTreeSet<_>>();
        let mut pending = VecDeque::from(parsed);
        let mut ordered = Vec::with_capacity(pending.len());
        let mut deferred = 0;
        while let Some(change) = pending.pop_front() {
            if change.deps().iter().all(|dep| available.contains(dep)) {
                available.insert(change.hash());
                ordered.push(change);
                deferred = 0;
            } else {
                deferred += 1;
                pending.push_back(change);
                if deferred == pending.len() {
                    return Ok(ChangeApply::MissingDependencies);
                }
            }
        }
        document
            .apply_changes(ordered)
            .map_err(BTreeError::custom)?;
        if document
            .get(ROOT, "value")
            .map_err(BTreeError::custom)?
            .is_none()
        {
            return Ok(ChangeApply::MissingDependencies);
        }
        read_document(&document)?;
        self.store_imported_document(id.to_vec(), document, previous_heads)
            .await?;
        Ok(ChangeApply::Applied)
    }

    /// Exports the latest snapshot for every key.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn export_snapshots(&self) -> BTreeResult<Vec<(DocumentChangeKey, Vec<u8>)>> {
        let documents = self.inner.range(..);
        pin_mut!(documents);
        let mut latest = BTreeMap::new();
        while let Some(item) = documents.next().await {
            let (id, document) = item?;
            let (key, _) = decode_document_id(&id)?;
            let snapshot = read_document(&document).map(|_| snapshot_parts(id, document));
            latest.insert(key, snapshot);
        }
        latest.into_values().collect()
    }

    /// Exports the latest snapshot for one key.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn export_snapshot(
        &self,
        key: &str,
    ) -> BTreeResult<Option<(DocumentChangeKey, Vec<u8>)>> {
        self.latest(key)
            .await?
            .map(|(id, document)| {
                read_document(&document)?;
                Ok(snapshot_parts(id, document))
            })
            .transpose()
    }

    /// Imports and reconciles one snapshot.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid snapshots, missing history, or storage failure.
    pub async fn import_snapshot(
        &mut self,
        snapshot: (DocumentChangeKey, Vec<u8>),
    ) -> BTreeResult<()> {
        let (key, payload) = snapshot;
        let (logical_key, generation) = decode_document_id(&key.id)?;
        let mut incoming = validate_snapshot(&key, &payload)?;
        let current = self.latest(&logical_key).await?;
        if let Some((id, mut current)) = current {
            let (_, current_generation) = decode_document_id(&id)?;
            if generation < current_generation {
                return Ok(());
            }
            if generation == current_generation {
                read_document(&current)?;
                let current_heads = head_hashes(&mut current.clone());
                let incoming_heads = incoming.get_heads();
                if incoming_heads
                    .iter()
                    .all(|head| current.get_change_by_hash(head).is_some())
                {
                    return Ok(());
                }
                let previous_heads = Some(current_heads.clone());
                let document = if current_heads
                    .iter()
                    .all(|head| incoming.get_change_by_hash(&ChangeHash(*head)).is_some())
                {
                    incoming
                } else {
                    current.merge(&mut incoming).map_err(BTreeError::custom)?;
                    read_document(&current)?;
                    current
                };
                return self
                    .store_imported_document(id, document, previous_heads)
                    .await;
            }
            self.remove_key_generations(&logical_key).await?;
        }
        self.store_imported_document(key.id, incoming, None).await
    }

    /// Commits the transaction and publishes committed events.
    ///
    /// # Errors
    ///
    /// Returns an error for document decoding or persistence failure.
    pub async fn commit(self) -> BTreeResult<()> {
        let invalidations = self
            .modified_keys
            .iter()
            .filter_map(|id| decode_document_id(id).ok())
            .map(|(key, generation)| StorageInvalidation::Key {
                table: String::new(),
                key: encode_document_id(&key, generation),
            })
            .collect::<Vec<_>>();
        self.inner.commit().await?;
        if !invalidations.is_empty() {
            self.change_signal.committed_with(invalidations);
        }
        Ok(())
    }

    /// Rolls back the transaction.
    ///
    /// # Errors
    ///
    /// Returns an error when rollback fails.
    pub async fn rollback(self) -> BTreeResult<()> {
        self.inner.rollback().await
    }

    async fn latest(&self, key: &str) -> BTreeResult<Option<(Vec<u8>, AutoCommit)>> {
        let documents = self.inner.range((
            Bound::Included(lower_id(key)),
            Bound::Included(upper_id(key)),
        ));
        pin_mut!(documents);
        let mut latest = None;
        while let Some(item) = documents.next().await {
            let (id, document) = item?;
            decode_document_id(&id)?;
            latest = Some((id, document));
        }
        Ok(latest)
    }

    async fn store_imported_document(
        &mut self,
        id: Vec<u8>,
        document: AutoCommit,
        previous_heads: Option<Vec<[u8; 32]>>,
    ) -> BTreeResult<()> {
        let mut document_for_heads = document.clone();
        if previous_heads.as_ref() != Some(&head_hashes(&mut document_for_heads)) {
            self.modified_keys.insert(id.clone());
        }
        self.inner.insert(id, document).await
    }

    async fn remove_key_generations(&mut self, key: &str) -> BTreeResult<()> {
        let entries = self.inner.remove_range((
            Bound::Included(lower_id(key)),
            Bound::Included(upper_id(key)),
        ));
        pin_mut!(entries);
        while let Some(entry) = entries.next().await {
            entry?;
        }
        Ok(())
    }
}

fn history_parts(id: Vec<u8>, mut document: AutoCommit) -> BTreeResult<KvHistory> {
    read_document(&document)?;
    Ok(KvHistory {
        id,
        heads: document
            .get_heads()
            .into_iter()
            .map(|hash| hash.0)
            .collect(),
        changes: document
            .get_changes(&[])
            .into_iter()
            .map(|change| ChangeSummary {
                hash: change.hash().0,
                deps: change.deps().iter().map(|hash| hash.0).collect(),
            })
            .collect(),
    })
}

fn head_hashes(document: &mut AutoCommit) -> Vec<[u8; 32]> {
    document
        .get_heads()
        .into_iter()
        .map(|hash| hash.0)
        .collect()
}

fn history_inventory(id: Vec<u8>, mut document: AutoCommit) -> KvHistoryInventory {
    KvHistoryInventory {
        id,
        head_digest: hash_heads(document.get_heads()),
        hashes: document
            .get_changes(&[])
            .into_iter()
            .map(|change| change.hash().0)
            .collect(),
    }
}

fn snapshot_parts(id: Vec<u8>, mut document: AutoCommit) -> (DocumentChangeKey, Vec<u8>) {
    let key = DocumentChangeKey::new_snapshot(id, hash_heads(document.get_heads()));
    (key, document.save())
}

fn validate_snapshot(key: &DocumentChangeKey, payload: &[u8]) -> BTreeResult<AutoCommit> {
    decode_document_id(&key.id)?;
    if key.r#type != btree_automerge::DocumentType::Snapshot {
        return Err(BTreeError::InvalidDocument);
    }
    let mut document = AutoCommit::load(payload).map_err(BTreeError::custom)?;
    if document.save() != payload || key.change_hash != hash_heads(document.get_heads()) {
        return Err(BTreeError::InvalidDocument);
    }
    read_document(&document)?;
    Ok(document)
}

fn visible_value(document: &AutoCommit, now: i64) -> BTreeResult<Option<Value>> {
    let state = read_document(document)?;
    Ok(
        if state.tombstone || state.expires_at.is_some_and(|expiry| now >= expiry) {
            None
        } else {
            state.value
        },
    )
}

fn validate_generation(generation: Uuid) -> BTreeResult<()> {
    if generation.get_version_num() != 7 {
        return Err(BTreeError::custom("Generation UUID must use version 7"));
    }
    Ok(())
}

fn logical_prefix(key: &str) -> Vec<u8> {
    let mut bytes = encoded_key_prefix(key);
    bytes.extend_from_slice(&[0, 0]);
    bytes
}

fn encoded_key_prefix(key: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(key.len());
    for byte in key.bytes() {
        if byte == 0 {
            bytes.extend_from_slice(&[0, 255]);
        } else {
            bytes.push(byte);
        }
    }
    bytes
}

fn prefix_end(mut prefix: Vec<u8>) -> Option<Vec<u8>> {
    let last_incrementable = prefix.iter().rposition(|byte| *byte < u8::MAX)?;
    prefix[last_incrementable] += 1;
    prefix.truncate(last_incrementable + 1);
    Some(prefix)
}

fn lower_id(key: &str) -> Vec<u8> {
    let mut id = logical_prefix(key);
    id.extend_from_slice(&[0; 16]);
    id
}

fn upper_id(key: &str) -> Vec<u8> {
    let mut id = logical_prefix(key);
    let mut generation = [255; 16];
    generation[6] = 0x7f;
    generation[8] = 0xbf;
    id.extend_from_slice(&generation);
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use btree::InMemoryBTree;
    use futures::executor::block_on;

    #[test]
    fn test_timestamp_provider() {
        let provider = || uuid::Timestamp::from_unix(uuid::NoContext, 0, 0);
        let store = KvStore::new(InMemoryBTree::new(), provider);
        let _tx = block_on(store.transaction()).unwrap();
    }
}
