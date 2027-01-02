use std::ops::{Bound, Range};

use automerge::{AutoCommit, Change, ChangeHash};
use btree::{BTreeError, BTreeRead, BTreeResult};
use btree_automerge::{
    AutomergeChangeStore, DocumentChangeKey, ReconstructedDocument, hash_heads,
    reconstruct_document,
};
use futures::{Stream, StreamExt, pin_mut};
use uuid::Uuid;

use value::Value;

use crate::{
    HistoryExport, KvHistorySummary, NativeChange, capacity::HistorySize, decode_document_id,
    value_document::read_document,
};

// Ordered document keys escape a leading zero, so none start with this prefix.
const SUMMARY_PREFIX: &[u8] = &[0, 0];

#[derive(Debug)]
pub struct KvReadSnapshot<T> {
    backend: T,
}

#[derive(Debug)]
pub struct StoredSummary {
    pub id: Vec<u8>,
    pub heads: Vec<ChangeHash>,
    pub size: HistorySize,
}

impl StoredSummary {
    fn discovery(self) -> KvHistorySummary {
        KvHistorySummary {
            id: self.id,
            head_digest: hash_heads(self.heads),
        }
    }
}

pub fn summary_key(id: &[u8]) -> Vec<u8> {
    [SUMMARY_PREFIX, id].concat()
}

pub fn summary_document_id(key: &[u8]) -> Option<&[u8]> {
    key.strip_prefix(SUMMARY_PREFIX)
}

fn summary_end() -> Vec<u8> {
    vec![0, 1]
}

fn decode_summary(key: &[u8], bytes: &[u8]) -> BTreeResult<StoredSummary> {
    let id = summary_document_id(key).ok_or(BTreeError::InvalidDocument)?;
    decode_document_id(id)?;
    let (size, heads) = bytes
        .split_at_checked(HistorySize::BYTES)
        .ok_or(BTreeError::InvalidDocument)?;
    let (heads, remainder) = heads.as_chunks::<32>();
    if !remainder.is_empty() || heads.is_empty() || !heads.is_sorted() {
        return Err(BTreeError::InvalidDocument);
    }
    Ok(StoredSummary {
        id: id.to_vec(),
        heads: heads.iter().copied().map(ChangeHash).collect(),
        size: HistorySize::decode(size)?,
    })
}

impl<T: BTreeRead<Vec<u8>, Vec<u8>>> KvReadSnapshot<T> {
    pub const fn new(backend: T) -> Self {
        Self { backend }
    }

    /// Reads one visible value from the snapshot.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn get(&self, key: &str, now: i64) -> BTreeResult<Option<Value>> {
        let Some(summary) = self.summary(key).await? else {
            return Ok(None);
        };
        visible_value(&self.load(&summary).await?.0, now)
    }

    /// Reads at most `limit` logical keys after the exclusive continuation, including tombstones.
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
        self.page(after_bounds(after), limit, now).await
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
        self.page(
            (
                Bound::Included(summary_key(&logical_prefix(lower))),
                Bound::Excluded(
                    upper.map_or_else(summary_end, |key| summary_key(&logical_prefix(key))),
                ),
            ),
            limit,
            now,
        )
        .await
    }

    async fn page(
        &self,
        bounds: (Bound<Vec<u8>>, Bound<Vec<u8>>),
        limit: usize,
        now: i64,
    ) -> BTreeResult<Vec<(String, Option<Value>)>> {
        let rows = self.entries(bounds);
        pin_mut!(rows);
        let mut page = Vec::new();
        while page.len() < limit {
            let Some(row) = rows.next().await else {
                break;
            };
            let summary = row?;
            let (key, _) = decode_document_id(&summary.id)?;
            page.push((key, visible_value(&self.load(&summary).await?.0, now)?));
        }
        Ok(page)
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
                Bound::Included(summary_key(&logical_prefix(&range.start))),
                Bound::Excluded(summary_key(&logical_prefix(&range.end))),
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
        let start = summary_key(&encoded_key_prefix(prefix));
        let end = prefix_end(start.clone());
        self.scan_bounds((Bound::Included(start), Bound::Excluded(end)), now)
            .await
    }

    /// Scans every visible value.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn scan_all(&self, now: i64) -> BTreeResult<Vec<(String, Value)>> {
        self.scan_bounds(after_bounds(None), now).await
    }

    async fn scan_bounds(
        &self,
        bounds: (Bound<Vec<u8>>, Bound<Vec<u8>>),
        now: i64,
    ) -> BTreeResult<Vec<(String, Value)>> {
        let rows = self.entries(bounds);
        pin_mut!(rows);
        let mut result = Vec::new();
        while let Some(row) = rows.next().await {
            let summary = row?;
            if let Some(value) = visible_value(&self.load(&summary).await?.0, now)? {
                result.push((decode_document_id(&summary.id)?.0, value));
            }
        }
        Ok(result)
    }

    /// Reads the latest Generation, including a Tombstone.
    /// # Errors
    /// Returns an error if the summary cannot be read.
    pub async fn generation(&self, key: &str) -> BTreeResult<Option<Uuid>> {
        self.summary(key)
            .await?
            .map(|summary| decode_document_id(&summary.id).map(|(_, generation)| generation))
            .transpose()
    }

    /// Returns the most recent generation and its heads without loading history.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or summary decoding failure.
    pub async fn heads(&self, key: &str) -> BTreeResult<Option<(Vec<u8>, Vec<[u8; 32]>)>> {
        Ok(self.summary(key).await?.map(|summary| {
            (
                summary.id,
                summary.heads.into_iter().map(|head| head.0).collect(),
            )
        }))
    }

    /// Reads a bounded page of current generations and head digests. The selected slice must
    /// be sorted and unique. `after` is an exclusive logical key in either selection mode.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or invalid summaries, or if the first summary exceeds the byte limit.
    pub async fn summaries(
        &self,
        keys: Option<&[String]>,
        after: Option<&str>,
        limit: usize,
        max_bytes: usize,
    ) -> BTreeResult<Vec<KvHistorySummary>> {
        let rows = async_stream::stream! {
            if let Some(keys) = keys {
                for key in keys.iter().filter(|key| after.is_none_or(|after| key.as_str() > after)) {
                    if let Some(summary) = self.summary(key).await? {
                        yield Ok(summary);
                    }
                }
            } else {
                let entries = self.entries(after_bounds(after));
                pin_mut!(entries);
                while let Some(summary) = entries.next().await {
                    yield summary;
                }
            }
        };
        pin_mut!(rows);
        let mut page = Vec::new();
        let mut id_bytes = 0usize;
        while page.len() < limit {
            let Some(summary) = rows.next().await else {
                break;
            };
            let summary = summary?;
            let next_bytes = id_bytes.saturating_add(summary.id.capacity());
            let capacity_limit =
                max_bytes.saturating_sub(next_bytes) / size_of::<KvHistorySummary>();
            if page.capacity().max(page.len() + 1) > capacity_limit {
                if page.is_empty() {
                    return Err(BTreeError::Capacity {
                        item: "KV summary bytes",
                        max: max_bytes,
                    });
                }
                break;
            }
            if page.len() == page.capacity() {
                let next_capacity = page
                    .capacity()
                    .saturating_mul(2)
                    .max(4)
                    .min(capacity_limit)
                    .min(limit);
                page.reserve_exact(next_capacity - page.len());
            }
            page.push(summary.discovery());
            id_bytes = next_bytes;
        }
        Ok(page)
    }

    /// Exports changes after a known frontier, or a snapshot of the latest generation.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure, or an invalid remote ID.
    pub async fn export_history(
        &self,
        key: &str,
        remote: Option<(&[u8], &[[u8; 32]])>,
    ) -> BTreeResult<HistoryExport> {
        let Some(summary) = self.summary(key).await? else {
            return Ok(HistoryExport::Unchanged);
        };
        let mut frontier = None;
        if let Some((remote_id, remote_heads)) = remote {
            if decode_document_id(remote_id)?.0 != key {
                return Err(BTreeError::InvalidDocument);
            }
            if summary.id.as_slice() < remote_id {
                return Ok(HistoryExport::Unchanged);
            }
            if summary.id == remote_id {
                let heads = remote_heads
                    .iter()
                    .copied()
                    .map(ChangeHash)
                    .collect::<Vec<_>>();
                if summary.heads == heads {
                    return Ok(HistoryExport::Unchanged);
                }
                frontier = Some(heads);
            }
        }
        let (mut document, _, _) = self.load(&summary).await?;
        read_document(&document)?;
        if let Some(heads) = frontier
            && !heads.is_empty()
            && document.get_missing_deps(&heads).is_empty()
        {
            return Ok(HistoryExport::Changes {
                id: summary.id,
                changes: document
                    .get_changes(&heads)
                    .iter()
                    .map(native_change)
                    .collect(),
            });
        }
        let key = DocumentChangeKey::new_snapshot(summary.id, hash_heads(summary.heads));
        Ok(HistoryExport::Snapshot {
            key,
            payload: document.save_after(&[]),
        })
    }

    /// Exports snapshots of every current generation, including tombstones.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or document decoding failure.
    pub async fn export_snapshots(&self) -> BTreeResult<Vec<(DocumentChangeKey, Vec<u8>)>> {
        let rows = self.entries(after_bounds(None));
        pin_mut!(rows);
        let mut snapshots = Vec::new();
        while let Some(row) = rows.next().await {
            let summary = row?;
            let (document, _, _) = self.load(&summary).await?;
            read_document(&document)?;
            snapshots.push(snapshot_parts(summary.id, document));
        }
        Ok(snapshots)
    }

    /// Lists the identity and the native heads of every current generation, including tombstones.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or summary decoding failure.
    pub async fn history_heads(&self) -> BTreeResult<Vec<(Vec<u8>, Vec<[u8; 32]>)>> {
        let rows = self.entries(after_bounds(None));
        pin_mut!(rows);
        let mut history = Vec::new();
        while let Some(row) = rows.next().await {
            let summary = row?;
            history.push((
                summary.id,
                summary.heads.into_iter().map(|head| head.0).collect(),
            ));
        }
        Ok(history)
    }

    /// Checks whether a generation contains the requested native changes.
    /// A later generation replaces every change of an earlier one.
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
        let Some(summary) = self.summary(key).await? else {
            return Ok(false);
        };
        let (_, current_generation) = decode_document_id(&summary.id)?;
        if current_generation != generation {
            return Ok(current_generation > generation);
        }
        if hashes
            .iter()
            .all(|hash| summary.heads.contains(&ChangeHash(*hash)))
        {
            return Ok(true);
        }
        let (mut document, _, _) = self.load(&summary).await?;
        Ok(hashes.iter().all(|hash| {
            document
                .get_change_meta_by_hash(&ChangeHash(*hash))
                .is_some()
        }))
    }

    /// Reads a stored summary by logical key.
    ///
    /// # Errors
    ///
    /// Returns an error for storage or summary decoding failure.
    pub async fn summary(&self, key: &str) -> BTreeResult<Option<StoredSummary>> {
        let start = summary_key(&logical_prefix(key));
        let end = prefix_end(start.clone());
        let rows = self.entries((Bound::Included(start), Bound::Excluded(end)));
        pin_mut!(rows);
        rows.next().await.transpose()
    }

    pub fn all_summaries(&self) -> impl Stream<Item = BTreeResult<StoredSummary>> {
        self.entries(after_bounds(None))
    }

    fn entries(
        &self,
        bounds: (Bound<Vec<u8>>, Bound<Vec<u8>>),
    ) -> impl Stream<Item = BTreeResult<StoredSummary>> {
        self.backend
            .range(bounds)
            .map(|row| row.and_then(|(key, data)| decode_summary(&key, &data)))
    }

    /// Reconstructs the summarized document and its physical delta cost.
    ///
    /// # Errors
    ///
    /// Returns an error for storage failure or history that does not match the summary.
    pub async fn load(&self, summary: &StoredSummary) -> BTreeResult<(AutoCommit, usize, usize)> {
        log::trace!(
            "load document {:?}",
            decode_document_id(&summary.id).map(|(key, _)| key)
        );
        let records = AutomergeChangeStore::new(&self.backend);
        let Some(ReconstructedDocument {
            doc: Some(mut document),
            deltas,
            bytes_size,
            ..
        }) = reconstruct_document(&records, &summary.id).await?
        else {
            return Err(BTreeError::InvalidDocument);
        };
        if document.get_heads() != summary.heads || !document.get_missing_deps(&[]).is_empty() {
            return Err(BTreeError::InvalidDocument);
        }
        Ok((document, deltas, bytes_size))
    }
}

fn after_bounds(after: Option<&str>) -> (Bound<Vec<u8>>, Bound<Vec<u8>>) {
    let start = after.map_or_else(
        || SUMMARY_PREFIX.to_vec(),
        |key| prefix_end(summary_key(&logical_prefix(key))),
    );
    (Bound::Included(start), Bound::Excluded(summary_end()))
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

fn prefix_end(mut prefix: Vec<u8>) -> Vec<u8> {
    let last = prefix
        .iter()
        .rposition(|byte| *byte < u8::MAX)
        .expect("summary prefix contains zeros");
    prefix[last] += 1;
    prefix.truncate(last + 1);
    prefix
}

pub fn visible_value(document: &AutoCommit, now: i64) -> BTreeResult<Option<Value>> {
    let state = read_document(document)?;
    if state.tombstone || state.expires_at.is_some_and(|expiry| now >= expiry) {
        Ok(None)
    } else {
        Ok(state.value)
    }
}

pub fn snapshot_parts(id: Vec<u8>, mut document: AutoCommit) -> (DocumentChangeKey, Vec<u8>) {
    let key = DocumentChangeKey::new_snapshot(id, hash_heads(document.get_heads()));
    (key, document.save())
}

pub fn native_change(change: &Change) -> NativeChange {
    NativeChange {
        hash: change.hash().0,
        deps: change.deps().iter().map(|hash| hash.0).collect(),
        payload: change.raw_bytes().to_vec(),
    }
}
