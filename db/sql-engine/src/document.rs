#[cfg(not(feature = "std"))]
use alloc::{string::String, vec::Vec};

use platform::MaybeSend;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use value::{Row, Value, ValueType};

use crate::{EngineResult, ReadTransaction, RowCodec, Uuid, WriteTransaction};

/// Opaque native history identity, independent of physical storage-record labels.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct DocumentChangeId(pub Vec<u8>);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct DocumentDigest(pub [u8; 32]);

const DOCUMENT_DIGEST_DOMAIN: &[u8] = b"ofdb-sql-document-digest-v1";

impl DocumentDigest {
    #[must_use]
    pub fn from_heads_and_metadata(heads: &[[u8; 32]], canonical_metadata: &[u8]) -> Self {
        let mut sorted = heads.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let mut hasher = Sha256::new();
        hasher.update(DOCUMENT_DIGEST_DOMAIN);
        hasher.update((sorted.len() as u64).to_le_bytes());
        for head in sorted {
            hasher.update(head);
        }
        hasher.update((canonical_metadata.len() as u64).to_le_bytes());
        hasher.update(canonical_metadata);
        Self(hasher.finalize().into())
    }

    #[must_use]
    pub fn from_metadata(canonical_metadata: &[u8]) -> Self {
        Self::from_heads_and_metadata(&[], canonical_metadata)
    }
}

/// History and metadata observed together in the caller's transaction snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DocumentSummary {
    pub digest: DocumentDigest,
    pub metadata: Vec<u8>,
    /// Actual native changes in dependency order, never physical record labels.
    pub changes: Vec<DocumentChangeId>,
}

#[derive(Debug)]
pub struct TableStateView {
    pub name: String,
    /// Decoder order in codec observations; scope-start order in candidate views.
    /// Rows are normalized by name; conflicts retain their actual column names.
    pub columns: Vec<String>,
    pub rows: Vec<RowStateView>,
}

#[derive(Debug)]
pub struct RowStateView {
    pub id: Uuid,
    pub row: Row,
    pub deleted: bool,
    pub conflicts: Vec<(String, Vec<Value>)>,
}

/// Compact per-row discovery metadata read from persisted row summaries.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RowSyncSummary {
    pub row: Uuid,
    pub digest: DocumentDigest,
    pub heads: Vec<[u8; 32]>,
    pub metadata_digest: DocumentDigest,
    pub deleted: bool,
    pub retained_bytes: u64,
}

/// Result of heads-based delta export for one row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExportedDelta {
    Changes(Vec<(DocumentChangeId, Vec<u8>)>),
    Diverged,
    UseSnapshot,
}

pub type InspectedHistory = (Row, Vec<Uuid>, Vec<(String, Value)>);

/// Transaction-bound row state, history and validation capabilities; no peer or protocol state.
pub trait RowReconciler: RowCodec {
    /// Observe every row, including tombstones and all losing conflict values,
    /// using the actual decoder column order/defaults from this immutable transaction.
    /// Conflict names refer to that same layout. Reject if it cannot be established,
    /// even for an empty table; stored positional fallback is not authoritative.
    /// Codecs without complete observations must reject instead of omitting evidence.
    fn observe_table_state<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
    ) -> impl Future<Output = EngineResult<TableStateView>> + MaybeSend {
        let _ = (transaction, table);
        async {
            Err(crate::EngineError::Unsupported(
                "Codec cannot observe complete table state",
            ))
        }
    }

    /// Inspects every historical operation, including overwritten/deleted properties.
    /// `payloads` is one row's staged chain in dependency order, applied on top of the stored history.
    /// Returns the merged row, schema references, and every historical column value
    /// (including layout defaults, overwritten/deleted and losing-conflict values).
    /// Codecs without complete-history validation must reject scoped sessions.
    fn inspect_history<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        payloads: &[&[u8]],
        metadata: &[u8],
        columns: &[(String, ValueType, Value, bool)],
    ) -> impl Future<Output = EngineResult<InspectedHistory>> + MaybeSend {
        let _ = (transaction, table, row, payloads, metadata, columns);
        async {
            Err(crate::EngineError::Unsupported(
                "Codec cannot inspect full scoped history",
            ))
        }
    }

    /// Summarizes history and metadata from this transaction, bounded by the returned
    /// metadata and inventory size. Native implementations avoid snapshot serialization.
    fn history_summary<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        max_bytes: usize,
    ) -> impl Future<Output = EngineResult<Option<DocumentSummary>>> + MaybeSend {
        async move {
            let state = self
                .export_state(transaction, table, row, max_bytes)
                .await?;
            let metadata = self.export_metadata(transaction, table, row).await?;
            if state.is_none() && metadata.is_empty() {
                return Ok(None);
            }
            if metadata.len() > max_bytes {
                return Err(crate::EngineError::custom(
                    "History summary exceeds byte budget",
                ));
            }
            let changes = self
                .change_inventory(transaction, table, row, max_bytes - metadata.len())
                .await?;
            let digest = self.manifest_digest(state.as_deref().unwrap_or_default(), &metadata)?;
            Ok(Some(DocumentSummary {
                digest,
                metadata,
                changes,
            }))
        }
    }

    fn row_ids<'a, T: ReadTransaction>(
        &'a self,
        transaction: &'a T,
        table: &'a str,
    ) -> impl futures::Stream<Item = EngineResult<Uuid>> + MaybeSend + 'a;
    /// Returns compact persisted summaries in ascending UUID order without loading documents when summaries exist.
    fn row_sync_summaries<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        after: Option<Uuid>,
        limit: Option<usize>,
    ) -> impl Future<Output = EngineResult<Vec<RowSyncSummary>>> + MaybeSend {
        async move {
            let mut ids = Vec::new();
            {
                let stream = self.row_ids(transaction, table);
                futures::pin_mut!(stream);
                while let Some(id) = futures::StreamExt::next(&mut stream).await {
                    let id = id?;
                    if after.is_some_and(|cursor| id <= cursor) {
                        continue;
                    }
                    ids.push(id);
                }
            }
            ids.sort_unstable();
            ids.dedup();
            if let Some(limit) = limit {
                ids.truncate(limit);
            }
            let mut summaries = Vec::with_capacity(ids.len());
            for row in ids {
                if let Some(summary) = self.row_sync_summary(transaction, table, row).await? {
                    summaries.push(summary);
                }
            }
            Ok(summaries)
        }
    }
    /// Reads one row's compact sync summary without loading document chunks when a summary record exists.
    fn row_sync_summary<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
    ) -> impl Future<Output = EngineResult<Option<RowSyncSummary>>> + MaybeSend {
        async move {
            let Some(summary) = self
                .history_summary(transaction, table, row, usize::MAX)
                .await?
            else {
                return Ok(None);
            };
            let heads = summary
                .changes
                .into_iter()
                .filter_map(|id| <[u8; 32]>::try_from(id.0.as_slice()).ok())
                .collect();
            let metadata_digest = DocumentDigest::from_metadata(&summary.metadata);
            Ok(Some(RowSyncSummary {
                row,
                digest: summary.digest,
                heads,
                metadata_digest,
                deleted: false,
                retained_bytes: summary.metadata.len() as u64,
            }))
        }
    }
    /// Exports missing native changes after `known_heads` when all remote heads exist locally.
    fn export_delta_after<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        known_heads: &[[u8; 32]],
        max_bytes: usize,
    ) -> impl Future<Output = EngineResult<ExportedDelta>> + MaybeSend {
        let _ = (transaction, table, row, known_heads, max_bytes);
        async { Ok(ExportedDelta::UseSnapshot) }
    }
    /// Returns a bounded, deterministic ancestor sample for diverged-branch negotiation.
    fn head_ancestors<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        max_hashes: usize,
    ) -> impl Future<Output = EngineResult<Vec<[u8; 32]>>> + MaybeSend {
        let _ = (transaction, table, row, max_hashes);
        async { Ok(Vec::new()) }
    }
    /// Exports native changes descending from known common hashes in `remote_ancestors`.
    fn export_delta_from_ancestors<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        remote_ancestors: &[[u8; 32]],
        max_bytes: usize,
    ) -> impl Future<Output = EngineResult<ExportedDelta>> + MaybeSend {
        let _ = (transaction, table, row, remote_ancestors, max_bytes);
        async { Ok(ExportedDelta::UseSnapshot) }
    }
    /// Returns `(row_id, digest)` for every row in `table` using persisted summaries when available.
    fn row_digests<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
    ) -> impl Future<Output = EngineResult<Vec<(Uuid, DocumentDigest)>>> + MaybeSend {
        async move {
            let mut ids = Vec::new();
            {
                let stream = self.row_ids(transaction, table);
                futures::pin_mut!(stream);
                while let Some(id) = futures::StreamExt::next(&mut stream).await {
                    ids.push(id?);
                }
            }
            let mut digests = Vec::with_capacity(ids.len());
            for row in ids {
                if let Some(summary) = self
                    .history_summary(transaction, table, row, usize::MAX)
                    .await?
                {
                    digests.push((row, summary.digest));
                }
            }
            Ok(digests)
        }
    }
    fn export_state<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        max_bytes: usize,
    ) -> impl Future<Output = EngineResult<Option<Vec<u8>>>> + MaybeSend;
    /// Computes a canonical digest from row state and canonical metadata.
    ///
    /// # Errors
    ///
    /// Returns an error when the backend cannot decode the state or compute the digest.
    fn manifest_digest(&self, state: &[u8], metadata: &[u8]) -> EngineResult<DocumentDigest>;
    fn merge_state<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        state: &[u8],
    ) -> impl Future<Output = EngineResult<(Option<Row>, Option<Row>)>> + MaybeSend;
    fn export_metadata<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
    ) -> impl Future<Output = EngineResult<Vec<u8>>> + MaybeSend;
    fn merge_metadata<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        metadata: &[u8],
    ) -> impl Future<Output = EngineResult<()>> + MaybeSend;
    /// Returns all known change IDs in dependency order, including snapshot-contained
    /// history, not just separately exportable deltas. Snapshot-only IDs may require
    /// full-state fallback from `Self::export_change`.
    fn change_inventory<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        max_bytes: usize,
    ) -> impl Future<Output = EngineResult<Vec<DocumentChangeId>>> + MaybeSend;
    /// Exports one native change by its actual identity, including snapshot-contained history.
    /// Returns `None` when unavailable; the caller may recover with full state.
    fn export_change<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        id: &DocumentChangeId,
        max_bytes: usize,
    ) -> impl Future<Output = EngineResult<Option<Vec<u8>>>> + MaybeSend;
    /// Exports several changes for one row from one reconstructed document.
    /// Results preserve the requested ID order. `None` means at least one change
    /// is unavailable and the caller must use a snapshot.
    fn export_changes<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        ids: &[DocumentChangeId],
        max_bytes: usize,
    ) -> impl Future<Output = EngineResult<Option<Vec<Vec<u8>>>>> + MaybeSend {
        async move {
            let mut remaining = max_bytes;
            let mut changes = Vec::with_capacity(ids.len());
            for id in ids {
                let Some(change) = self
                    .export_change(transaction, table, row, id, remaining)
                    .await?
                else {
                    return Ok(None);
                };
                remaining = remaining.saturating_sub(change.len());
                changes.push(change);
            }
            Ok(Some(changes))
        }
    }
    /// Reports whether `candidate_state` and metadata include all history in the
    /// current row. `None` requests the caller to verify by re-export after merge.
    fn snapshot_extends<T: ReadTransaction>(
        &self,
        transaction: &T,
        table: &str,
        row: Uuid,
        current_state: &[u8],
        current_metadata: &[u8],
        candidate_state: &[u8],
        candidate_metadata: &[u8],
    ) -> impl Future<Output = EngineResult<Option<bool>>> + MaybeSend {
        let _ = (
            transaction,
            table,
            row,
            current_state,
            current_metadata,
            candidate_state,
            candidate_metadata,
        );
        async { Ok(None) }
    }
    /// Validates the advertised identity and every payload dependency before writing.
    /// Native payloads may contain several changes. Known history is an idempotent no-op;
    /// unresolved dependencies return `EngineError::SyncDependencyUnavailable`.
    /// Engine-managed rows must be applied through the engine's validated mutation scope.
    fn apply_change<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        id: &DocumentChangeId,
        payload: &[u8],
    ) -> impl Future<Output = EngineResult<(Option<Row>, Option<Row>)>> + MaybeSend;
    /// Applies several changes for one row against a single loaded document when supported.
    fn apply_changes<T: WriteTransaction>(
        &self,
        transaction: &mut T,
        table: &str,
        row: Uuid,
        changes: &[(DocumentChangeId, &[u8])],
    ) -> impl Future<Output = EngineResult<(Option<Row>, Option<Row>)>> + MaybeSend {
        async move {
            let mut first_old = None;
            let mut last_new = None;
            for (index, (id, payload)) in changes.iter().enumerate() {
                let (old, new) = self
                    .apply_change(transaction, table, row, id, payload)
                    .await?;
                if index == 0 {
                    first_old = old;
                }
                last_new = new;
            }
            Ok((first_old, last_new))
        }
    }
}
