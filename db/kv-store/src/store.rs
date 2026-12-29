use core::{fmt, time::Duration};
use std::{collections::BTreeSet, ops::Range};

use automerge::{ActorId, AutoCommit, Change, ChangeHash, ROOT, ReadDoc};
use btree::{
    BTree, BTreeError, BTreeRead, BTreeResult, BTreeTransaction, ChangeWork, StorageInvalidation,
};
use btree_automerge::{
    AutomergeChangeStore, CompactionPolicy, DocumentChangeKey, ThresholdPolicy, hash_heads,
    run_compaction,
};
use futures::{StreamExt, pin_mut};
use uuid::{Timestamp, Uuid};

use value::Value;

use crate::{
    ChangeApply, ChangeSummary, KvHistory, KvHistoryInventory, KvReadSnapshot, NativeChange,
    capacity::{
        HistorySize, MAX_CHANGE_BYTES, MAX_HISTORY_BYTES, limit, validate_key, validate_value,
    },
    decode_document_id, encode_document_id,
    read_snapshot::{
        StoredSummary, native_change, snapshot_parts, summary_document_id, summary_key,
        visible_value,
    },
    value_document::{new_document, read_document, write_live, write_tombstone},
};

pub type TimestampProvider = fn() -> Timestamp;

// A zero prefix disjoint from encoded document IDs and summary keys.
const LOCAL_PREFIX: &[u8] = &[0, 1, 0];

/// A generation change also invalidates latest-generation selection for its key.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KvInvalidation {
    All,
    Generation { key: String, generation: Uuid },
}

/// History records can be rewritten without changing the document. Logical changes
/// always update the summary in the same transaction. Keep unknown keys for fallback.
#[must_use]
pub fn tracks_commit_key(key: &[u8]) -> bool {
    !key.starts_with(LOCAL_PREFIX)
        && (summary_document_id(key).is_some()
            || DocumentChangeKey::decode_ordered(key)
                .and_then(|change| decode_document_id(&change.id))
                .is_err())
}

/// Decodes physical changes for the owned table. A gap or unknown key requires full comparison.
#[must_use]
pub fn committed_invalidations(storage_table: &str, work: &ChangeWork) -> Vec<KvInvalidation> {
    let mut result = BTreeSet::new();
    for invalidation in work.invalidations() {
        let key = match invalidation {
            StorageInvalidation::All => return vec![KvInvalidation::All],
            StorageInvalidation::Table(table) if table == storage_table => {
                return vec![KvInvalidation::All];
            }
            StorageInvalidation::Key { table, key } if table == storage_table => key,
            _ => continue,
        };
        if key.starts_with(LOCAL_PREFIX) {
            continue;
        }
        let decoded = summary_document_id(key).map_or_else(
            || {
                DocumentChangeKey::decode_ordered(key)
                    .and_then(|change| decode_document_id(&change.id))
            },
            decode_document_id,
        );
        let Ok((key, generation)) = decoded else {
            return vec![KvInvalidation::All];
        };
        result.insert(KvInvalidation::Generation { key, generation });
    }
    result.into_iter().collect()
}

#[derive(Clone)]
pub struct KvStore<B>
where
    B: BTree<Vec<u8>, Vec<u8>>,
{
    inner: B,
    timestamp_provider: TimestampProvider,
    actor: ActorId,
}

impl<B> fmt::Debug for KvStore<B>
where
    B: BTree<Vec<u8>, Vec<u8>> + fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KvStore")
            .field("inner", &self.inner)
            .field("timestamp_provider", &self.timestamp_provider)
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
            actor: ActorId::random(),
        }
    }

    /// Returns the physical tree owned by this store.
    pub const fn backend(&self) -> &B {
        &self.inner
    }

    /// Opens a consistent view for discovery, export, or queries.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend cannot open a read snapshot.
    pub async fn read_snapshot(
        &self,
    ) -> BTreeResult<KvReadSnapshot<impl BTreeRead<Vec<u8>, Vec<u8>>>> {
        self.inner.read_snapshot().await.map(KvReadSnapshot::new)
    }

    /// Reads a single key without opening a write transaction.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn read_key(&self, key: &str, now: i64) -> BTreeResult<Option<Value>> {
        self.read_snapshot().await?.get(key, now).await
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
        self.read_snapshot()
            .await?
            .read_page(after, limit, now)
            .await
    }

    /// Reads one page inside inclusive lower and exclusive upper key bounds.
    /// # Errors
    /// Returns an error for storage or document decoding failure.
    pub async fn read_range_page(
        &self,
        lower: &str,
        upper: Option<&str>,
        limit: usize,
        now: i64,
    ) -> BTreeResult<Vec<(String, Option<Value>)>> {
        self.read_snapshot()
            .await?
            .read_range_page(lower, upper, limit, now)
            .await
    }

    /// Reads the latest Generation, including a Tombstone.
    /// # Errors
    /// Returns an error if the summary cannot be read.
    pub async fn generation(&self, key: &str) -> BTreeResult<Option<Uuid>> {
        self.read_snapshot().await?.generation(key).await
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
            inner: AutomergeChangeStore::new(inner),
            actor: self.actor.clone(),
            timestamp_provider: self.timestamp_provider,
        })
    }
}

pub struct KvTransaction<T>
where
    T: BTreeTransaction<Vec<u8>, Vec<u8>>,
{
    inner: AutomergeChangeStore<T>,
    actor: ActorId,
    timestamp_provider: TimestampProvider,
}

impl<T> fmt::Debug for KvTransaction<T>
where
    T: BTreeTransaction<Vec<u8>, Vec<u8>> + fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KvTransaction")
            .field("inner", &self.inner)
            .field("timestamp_provider", &self.timestamp_provider)
            .finish_non_exhaustive()
    }
}

impl<T> KvTransaction<T>
where
    T: BTreeTransaction<Vec<u8>, Vec<u8>>,
{
    const fn read(&self) -> KvReadSnapshot<&T> {
        KvReadSnapshot::new(self.inner.backend())
    }

    /// Reads the latest Generation, including a Tombstone.
    /// # Errors
    /// Returns an error if the summary cannot be read.
    pub async fn generation(&self, key: &str) -> BTreeResult<Option<Uuid>> {
        self.read().generation(key).await
    }

    /// Records an immutable local binding in the same transaction as logical writes.
    /// Returns false if this key already has a different value.
    /// # Errors
    /// Returns an error if the local record cannot be read or written.
    pub async fn bind_local(&mut self, key: &[u8], value: &[u8]) -> BTreeResult<bool> {
        let key = [LOCAL_PREFIX, key].concat();
        if let Some(previous) = self.inner.backend().get(&key).await? {
            return Ok(previous == value);
        }
        self.inner.backend_mut().insert(key, value.to_vec()).await?;
        Ok(true)
    }

    /// Gets the latest visible value for a key.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn get(&self, key: &str, now: i64) -> BTreeResult<Option<Value>> {
        self.read().get(key, now).await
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
        self.read().scan(range, now).await
    }

    /// Scans visible values whose keys start with a prefix.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn scan_prefix(&self, prefix: &str, now: i64) -> BTreeResult<Vec<(String, Value)>> {
        self.read().scan_prefix(prefix, now).await
    }

    /// Scans every visible value.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn scan_all(&self, now: i64) -> BTreeResult<Vec<(String, Value)>> {
        self.read().scan_all(now).await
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
        let read = self.read();
        let summaries = read.all_summaries();
        pin_mut!(summaries);
        let mut remaining = max_generations;
        let mut keys = Vec::new();
        while let Some(summary) = summaries.next().await {
            let Some(next) = remaining.checked_sub(1) else {
                return Ok(None);
            };
            remaining = next;
            let summary = summary?;
            if visible_value(&read.load(&summary).await?.0, now)?.is_some() {
                keys.push(decode_document_id(&summary.id)?.0);
            }
        }
        Ok(Some(keys))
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
        validate_key(key)?;
        validate_value(&value)?;
        let read = self.read();
        let current = read.summary(key).await?;
        let previous = if let Some(summary) = &current {
            let (mut document, deltas, bytes) = read.load(summary).await?;
            if !read_document(&document)?.tombstone {
                document.set_actor(self.actor.clone());
                write_live(&mut document, value, expires_at)?;
                let id = summary.id.clone();
                return self
                    .persist(id, document, current, (deltas, bytes), false)
                    .await;
            }
            Some(decode_document_id(&summary.id)?.1)
        } else {
            None
        };
        let generation = next_generation((self.timestamp_provider)(), previous)?;
        let document = new_document(self.actor.clone(), value, expires_at)?;
        self.persist(
            encode_document_id(key, generation),
            document,
            current,
            (0, 0),
            false,
        )
        .await
    }

    /// Deletes a key by writing a tombstone.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document failure.
    pub async fn delete(&mut self, key: &str) -> BTreeResult<()> {
        let read = self.read();
        let Some(summary) = read.summary(key).await? else {
            return Ok(());
        };
        let (mut document, deltas, bytes) = read.load(&summary).await?;
        if read_document(&document)?.tombstone {
            return Ok(());
        }
        document.set_actor(self.actor.clone());
        write_tombstone(&mut document)?;
        self.persist(
            summary.id.clone(),
            document,
            Some(summary),
            (deltas, bytes),
            true,
        )
        .await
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
        let read = self.read();
        let Some(summary) = read.summary(key).await? else {
            return Ok(false);
        };
        let (_, current_generation) = decode_document_id(&summary.id)?;
        if current_generation != generation {
            return Ok(current_generation > generation);
        }
        let (mut document, _, _) = read.load(&summary).await?;
        Ok(hashes.iter().all(|hash| {
            document
                .get_change_meta_by_hash(&ChangeHash(*hash))
                .is_some()
        }))
    }

    /// Returns histories for the latest generation of every key.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn histories(&self) -> BTreeResult<Vec<KvHistory>> {
        let read = self.read();
        let rows = read.all_summaries();
        pin_mut!(rows);
        let mut histories = Vec::new();
        while let Some(summary) = rows.next().await {
            let summary = summary?;
            let document = read.load(&summary).await?.0;
            histories.push(history_parts(summary.id, document)?);
        }
        Ok(histories)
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
        let read = self.read();
        let rows = read.all_summaries();
        pin_mut!(rows);
        let mut inventories = Vec::new();
        while let Some(summary) = rows.next().await {
            let summary = summary?;
            let document = read.load(&summary).await?.0;
            inventories.push(history_inventory(summary.id, document));
        }
        Ok(inventories)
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
        let (key, _) = decode_document_id(id)?;
        let read = self.read();
        let Some(summary) = read.summary(&key).await?.filter(|summary| summary.id == id) else {
            return Ok(Vec::new());
        };
        let (mut document, _, _) = read.load(&summary).await?;
        read_document(&document)?;
        let known = known.iter().collect::<BTreeSet<_>>();
        Ok(document
            .get_changes(&[])
            .iter()
            .filter(|change| !known.contains(&change.hash().0))
            .map(native_change)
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
        let (key, _) = decode_document_id(id)?;
        validate_key(&key)?;
        let read = self.read();
        let current = read.summary(&key).await?;
        if current
            .as_ref()
            .is_some_and(|summary| summary.id.as_slice() > id)
        {
            return Ok(ChangeApply::Applied);
        }
        let (mut document, deltas, bytes) = match &current {
            Some(summary) if summary.id == id => read.load(summary).await?,
            _ => (AutoCommit::new(), 0, 0),
        };
        let parsed = changes
            .iter()
            .map(|claimed| {
                limit("change bytes", claimed.payload.len(), MAX_CHANGE_BYTES)?;
                let change = Change::from_bytes(claimed.payload.clone())
                    .map_err(|_error| BTreeError::InvalidDocument)?;
                if change.hash().0 != claimed.hash
                    || !change
                        .deps()
                        .iter()
                        .map(|hash| hash.0)
                        .eq(claimed.deps.iter().copied())
                {
                    return Err(BTreeError::InvalidDocument);
                }
                Ok(change)
            })
            .collect::<BTreeResult<Vec<_>>>()?;
        let hashes: Vec<_> = parsed.iter().map(Change::hash).collect();
        document.apply_changes(parsed).map_err(BTreeError::custom)?;
        if !document.get_missing_deps(&hashes).is_empty()
            || document
                .get(ROOT, "value")
                .map_err(BTreeError::custom)?
                .is_none()
        {
            return Ok(ChangeApply::MissingDependencies);
        }
        let tombstone = read_document(&document)?.tombstone;
        self.persist(id.to_vec(), document, current, (deltas, bytes), tombstone)
            .await?;
        Ok(ChangeApply::Applied)
    }

    /// Exports the latest snapshot for every key.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn export_snapshots(&self) -> BTreeResult<Vec<(DocumentChangeKey, Vec<u8>)>> {
        self.read().export_snapshots().await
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
        let parsed = || validate_snapshot(&key, &payload);
        self.reconcile_snapshot(&key, parsed).await
    }

    /// Reconciles a snapshot already reconstructed from bounded wire history.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid identity, history, capacity, or storage failure.
    pub async fn import_snapshot_document(
        &mut self,
        key: &DocumentChangeKey,
        mut document: AutoCommit,
    ) -> BTreeResult<()> {
        self.reconcile_snapshot(key, || {
            if key.r#type != btree_automerge::DocumentType::Snapshot
                || key.change_hash != hash_heads(document.get_heads())
            {
                return Err(BTreeError::InvalidDocument);
            }
            read_document(&document)?;
            Ok(document)
        })
        .await
    }

    async fn reconcile_snapshot(
        &mut self,
        key: &DocumentChangeKey,
        parse: impl FnOnce() -> BTreeResult<AutoCommit> + Send,
    ) -> BTreeResult<()> {
        let (logical_key, _) = decode_document_id(&key.id)?;
        validate_key(&logical_key)?;
        let read = self.read();
        let current = read.summary(&logical_key).await?;
        if current.as_ref().is_some_and(|summary| summary.id > key.id) {
            return Ok(());
        }
        let mut incoming = parse()?;
        if let Some(summary) = &current
            && summary.id == key.id
        {
            let incoming_heads = incoming.get_heads();
            if incoming_heads == summary.heads {
                return Ok(());
            }
            let (mut document, deltas, bytes) = read.load(summary).await?;
            if document.get_missing_deps(&incoming_heads).is_empty() {
                return Ok(());
            }
            document.merge(&mut incoming).map_err(BTreeError::custom)?;
            let tombstone = read_document(&document)?.tombstone;
            return self
                .persist(
                    key.id.clone(),
                    document,
                    current,
                    (deltas, bytes),
                    tombstone,
                )
                .await;
        }
        let tombstone = read_document(&incoming)?.tombstone;
        self.persist(key.id.clone(), incoming, current, (0, 0), tombstone)
            .await
    }

    /// Commits the transaction through its storage backend.
    ///
    /// # Errors
    ///
    /// Returns an error for document decoding or persistence failure.
    pub async fn commit(self) -> BTreeResult<()> {
        self.inner.commit().await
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
        let read = self.read();
        let Some(summary) = read.summary(key).await? else {
            return Ok(None);
        };
        let (document, _, _) = read.load(&summary).await?;
        Ok(Some((summary.id, document)))
    }

    async fn persist(
        &mut self,
        id: Vec<u8>,
        mut document: AutoCommit,
        current: Option<StoredSummary>,
        (deltas, bytes): (usize, usize),
        tombstone: bool,
    ) -> BTreeResult<()> {
        let heads = document.get_heads();
        let retained = current.as_ref().filter(|summary| summary.id == id);
        let size = if let Some(summary) = retained {
            if heads == summary.heads {
                return Ok(());
            }
            let changes = document.get_changes(&summary.heads);
            let size = summary
                .size
                .with_changes(&changes, heads.len(), tombstone)?;
            let delta = changes
                .iter()
                .flat_map(|change| change.raw_bytes().iter().copied())
                .collect::<Vec<_>>();
            if ThresholdPolicy::default().should_compact(deltas + 1, bytes + delta.len()) {
                run_compaction(&mut self.inner, &id, &mut document).await?;
            } else {
                let key = DocumentChangeKey::new_incremental(
                    id.clone(),
                    hash_heads(heads.iter().copied()),
                );
                self.inner.insert(key, delta).await?;
            }
            size
        } else {
            let size = HistorySize::default().with_changes(
                &document.get_changes(&[]),
                heads.len(),
                tombstone,
            )?;
            if let Some(current) = current {
                self.remove_generation(&current.id).await?;
            }
            let key =
                DocumentChangeKey::new_snapshot(id.clone(), hash_heads(heads.iter().copied()));
            self.inner.insert(key, document.save()).await?;
            size
        };
        self.inner
            .backend_mut()
            .insert(
                summary_key(&id),
                size.encode()
                    .chain(heads.into_iter().flat_map(|head| head.0))
                    .collect(),
            )
            .await?;
        Ok(())
    }

    async fn remove_generation(&mut self, id: &Vec<u8>) -> BTreeResult<()> {
        {
            let entries = self.inner.remove_range(DocumentChangeKey::range_for(id));
            pin_mut!(entries);
            while let Some(entry) = entries.next().await {
                entry?;
            }
        }
        self.inner.backend_mut().remove(&summary_key(id)).await?;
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

fn validate_snapshot(key: &DocumentChangeKey, payload: &[u8]) -> BTreeResult<AutoCommit> {
    decode_document_id(&key.id)?;
    if key.r#type != btree_automerge::DocumentType::Snapshot {
        return Err(BTreeError::InvalidDocument);
    }
    limit("snapshot bytes", payload.len(), MAX_HISTORY_BYTES)?;
    let mut document = AutoCommit::load(payload).map_err(BTreeError::custom)?;
    if document.save() != payload || key.change_hash != hash_heads(document.get_heads()) {
        return Err(BTreeError::InvalidDocument);
    }
    read_document(&document)?;
    Ok(document)
}

fn next_generation(timestamp: Timestamp, previous: Option<Uuid>) -> BTreeResult<Uuid> {
    let candidate = Uuid::new_v7(timestamp);
    let Some(previous) = previous.filter(|previous| candidate <= *previous) else {
        return Ok(candidate);
    };
    let (seconds, nanos) = previous
        .get_timestamp()
        .expect("decoded UUIDv7 generation has a timestamp")
        .to_unix();
    let next = Duration::new(seconds, nanos) + Duration::from_millis(1);
    // Advance the time field and leave the entire payload random for independent peers.
    let candidate = Uuid::new_v7(Timestamp::from_unix_time(
        next.as_secs(),
        next.subsec_nanos(),
        0,
        0,
    ));
    if candidate <= previous {
        return Err(BTreeError::custom(
            "UUIDv7 generation timestamp is exhausted",
        ));
    }
    Ok(candidate)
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
