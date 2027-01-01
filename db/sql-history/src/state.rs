use alloc::{string::String, vec::Vec};

use engine::{EngineResult, Uuid};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::SyncRowCodec;
pub use engine::{DocumentChangeId as SyncChangeId, DocumentDigest as StateDigest};

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum SyncKey {
    Row { table: String, row: Uuid },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SyncStateUnit {
    pub key: SyncKey,
    pub state: Vec<u8>,
    pub metadata: Vec<u8>,
    pub digest: StateDigest,
}

impl SyncStateUnit {
    #[must_use]
    pub const fn with_digest(
        key: SyncKey,
        state: Vec<u8>,
        metadata: Vec<u8>,
        digest: StateDigest,
    ) -> Self {
        Self {
            key,
            state,
            metadata,
            digest,
        }
    }

    /// Constructs a state unit whose digest is computed by the owning codec.
    ///
    /// # Errors
    ///
    /// Returns an error when the codec cannot decode the row state or metadata.
    pub fn from_codec<R: SyncRowCodec>(
        codec: &R,
        key: SyncKey,
        state: Vec<u8>,
        metadata: Vec<u8>,
    ) -> EngineResult<Self> {
        let digest = codec.manifest_digest(&state, &metadata)?;
        Ok(Self {
            key,
            state,
            metadata,
            digest,
        })
    }

    /// Verifies this unit's digest using the owning codec's canonical digest rules.
    ///
    /// # Errors
    ///
    /// Returns an error when the codec cannot decode the row state or metadata.
    pub fn verify_with_codec<R: SyncRowCodec>(&self, codec: &R) -> EngineResult<bool> {
        Ok(codec.manifest_digest(&self.state, &self.metadata)? == self.digest)
    }
}

/// SHA-256 revision of the ordered catalog and row history, not of the visible SQL rows.
pub type HistoryRevision = [u8; 32];

/// Identifies an exact publication within one destination database.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct HistoryPublication {
    pub operation: Uuid,
    pub expected: HistoryRevision,
    pub candidate: HistoryRevision,
}

/// Computes a revision for canonical `(SyncKey, StateDigest)` entries in key order.
pub fn history_revision_from_digests<'a>(
    entries: impl IntoIterator<Item = (&'a SyncKey, StateDigest)>,
) -> HistoryRevision {
    let mut hash = Sha256::new();
    hash.update(b"ofdb-sql-history-revision-v1");
    for (SyncKey::Row { table, row }, digest) in entries {
        hash.update((table.len() as u64).to_le_bytes());
        hash.update(table.as_bytes());
        hash.update(row.as_bytes());
        hash.update(digest.0);
    }
    hash.finalize().into()
}

/// Computes a revision for history units in canonical key order.
#[must_use]
pub fn history_revision(units: &[SyncStateUnit]) -> HistoryRevision {
    history_revision_from_digests(units.iter().map(|unit| (&unit.key, unit.digest)))
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct SyncManifest {
    pub entries: Vec<(SyncKey, StateDigest)>,
}

impl SyncManifest {
    #[must_use]
    pub fn new(mut entries: Vec<(SyncKey, StateDigest)>) -> Self {
        entries.sort_unstable_by(|left, right| left.0.cmp(&right.0));
        entries.dedup_by(|left, right| left.0 == right.0);
        Self { entries }
    }

    #[must_use]
    pub fn contains(&self, key: &SyncKey, digest: StateDigest) -> bool {
        self.entries
            .binary_search_by(|(candidate, _)| candidate.cmp(key))
            .is_ok_and(|index| self.entries[index].1 == digest)
    }
}

#[cfg(test)]
mod tests {
    use alloc::{string::String, vec, vec::Vec};
    use core::{future::ready, slice::from_ref};

    use engine::{
        DocumentDigest, EngineError, EngineResult, ReadTransaction, RowCodec, RowReconciler, Uuid,
        WriteTransaction,
    };
    use futures::{Stream, executor::block_on, stream};
    use sha2::{Digest, Sha256};
    use value::{Row, Value};

    use super::{SyncKey, SyncStateUnit, history_revision, history_revision_from_digests};

    struct DigestCodec;

    impl RowCodec for DigestCodec {
        fn ensure_table<T: WriteTransaction>(
            &self,
            _tx: &mut T,
            _table: &str,
        ) -> impl Future<Output = EngineResult<()>> {
            ready(Ok(()))
        }
        fn drop_table<T: WriteTransaction>(
            &self,
            _tx: &mut T,
            _table: &str,
        ) -> impl Future<Output = EngineResult<()>> {
            ready(Ok(()))
        }
        fn get_row<T: ReadTransaction>(
            &self,
            _tx: &T,
            _table: &str,
            _row: &Uuid,
        ) -> impl Future<Output = EngineResult<Option<Row>>> {
            ready(Ok(None))
        }
        fn scan_rows<'a, T: ReadTransaction>(
            &'a self,
            _tx: &'a T,
            _table: &'a str,
            _catalog: Option<engine::RowCatalog<'a>>,
        ) -> impl Stream<Item = EngineResult<(Uuid, Row)>> + platform::MaybeSend + 'a {
            stream::empty()
        }
        fn put_row<T: WriteTransaction>(
            &self,
            _tx: &mut T,
            _table: &str,
            _row: Uuid,
            _value: Row,
        ) -> impl Future<Output = EngineResult<()>> {
            ready(Ok(()))
        }
        fn remove_row<T: WriteTransaction>(
            &self,
            _tx: &mut T,
            _table: &str,
            _row: &Uuid,
        ) -> impl Future<Output = EngineResult<Option<Row>>> {
            ready(Ok(None))
        }
        fn encode_row<T: ReadTransaction>(
            &self,
            _tx: &T,
            _table: &str,
            _row: &Uuid,
            _value: &Row,
            _changed: &[usize],
        ) -> impl Future<Output = EngineResult<Vec<u8>>> {
            ready(Ok(Vec::new()))
        }
        fn conflicted_columns<T: ReadTransaction>(
            &self,
            _tx: &T,
            _table: &str,
            _row: &Uuid,
            _table_rows: &[(Uuid, Row)],
            _table_fields: &[(Uuid, Row)],
        ) -> impl Future<Output = EngineResult<Vec<usize>>> {
            ready(Ok(Vec::new()))
        }
        fn conflict_values<T: ReadTransaction>(
            &self,
            _tx: &T,
            _table: &str,
            _row: &Uuid,
        ) -> impl Future<Output = EngineResult<Vec<(usize, Vec<Value>)>>> {
            ready(Ok(Vec::new()))
        }
        fn encode_resolution<T: ReadTransaction>(
            &self,
            _tx: &T,
            _table: &str,
            _row: &Uuid,
            _value: &Row,
            _changed: &[usize],
        ) -> impl Future<Output = EngineResult<Vec<u8>>> {
            ready(Ok(Vec::new()))
        }
        fn merge_row<T: WriteTransaction>(
            &self,
            _tx: &mut T,
            _table: &str,
            _row: Uuid,
            _value: &[u8],
        ) -> impl Future<Output = EngineResult<(Option<Row>, Option<Row>)>> {
            ready(Ok((None, None)))
        }
        fn delete_row<T: WriteTransaction>(
            &self,
            _tx: &mut T,
            _table: &str,
            _row: &Uuid,
        ) -> impl Future<Output = EngineResult<(Option<Row>, Option<Row>)>> {
            ready(Ok((None, None)))
        }
        fn row_is_deleted<T: ReadTransaction>(
            &self,
            _tx: &T,
            _table: &str,
            _row: &Uuid,
        ) -> impl Future<Output = EngineResult<bool>> {
            ready(Ok(false))
        }
    }

    impl RowReconciler for DigestCodec {
        fn row_ids<'a, T: ReadTransaction>(
            &'a self,
            _tx: &'a T,
            _table: &'a str,
        ) -> impl Stream<Item = EngineResult<Uuid>> + platform::MaybeSend + 'a {
            stream::empty()
        }
        fn export_state<T: ReadTransaction>(
            &self,
            _tx: &T,
            _table: &str,
            _row: Uuid,
            _max: usize,
        ) -> impl Future<Output = EngineResult<Option<Vec<u8>>>> {
            ready(Ok(None))
        }
        fn manifest_digest(&self, state: &[u8], metadata: &[u8]) -> EngineResult<DocumentDigest> {
            let heads = if state.is_empty() {
                Vec::new()
            } else {
                vec![Sha256::digest(state).into()]
            };
            Ok(DocumentDigest::from_heads_and_metadata(&heads, metadata))
        }
        fn merge_state<T: WriteTransaction>(
            &self,
            _tx: &mut T,
            _table: &str,
            _row: Uuid,
            _state: &[u8],
        ) -> impl Future<Output = EngineResult<(Option<Row>, Option<Row>)>> {
            ready(Ok((None, None)))
        }
        fn export_metadata<T: ReadTransaction>(
            &self,
            _tx: &T,
            _table: &str,
            _row: Uuid,
        ) -> impl Future<Output = EngineResult<Vec<u8>>> {
            ready(Ok(Vec::new()))
        }
        fn merge_metadata<T: WriteTransaction>(
            &self,
            _tx: &mut T,
            _table: &str,
            _row: Uuid,
            _metadata: &[u8],
        ) -> impl Future<Output = EngineResult<()>> {
            ready(Ok(()))
        }
        fn change_inventory<T: ReadTransaction>(
            &self,
            _tx: &T,
            _table: &str,
            _row: Uuid,
            _max: usize,
        ) -> impl Future<Output = EngineResult<Vec<engine::DocumentChangeId>>> {
            ready(Ok(Vec::new()))
        }
        fn export_change<T: ReadTransaction>(
            &self,
            _tx: &T,
            _table: &str,
            _row: Uuid,
            _id: &engine::DocumentChangeId,
            _max: usize,
        ) -> impl Future<Output = EngineResult<Option<Vec<u8>>>> {
            ready(Ok(None))
        }
        fn apply_change<T: WriteTransaction>(
            &self,
            _tx: &mut T,
            _table: &str,
            _row: Uuid,
            _id: &engine::DocumentChangeId,
            _payload: &[u8],
        ) -> impl Future<Output = EngineResult<(Option<Row>, Option<Row>)>> {
            ready(Err(EngineError::Unsupported("unused")))
        }
    }

    #[test]
    fn document_digest_is_order_independent_for_heads_and_sensitive_to_parts() {
        let a = [1u8; 32];
        let b = [2u8; 32];
        let c = [3u8; 32];
        assert_eq!(
            DocumentDigest::from_heads_and_metadata(&[b, a], b"meta"),
            DocumentDigest::from_heads_and_metadata(&[a, b], b"meta")
        );
        assert_ne!(
            DocumentDigest::from_heads_and_metadata(&[a, b], b"meta"),
            DocumentDigest::from_heads_and_metadata(&[a, c], b"meta")
        );
        assert_ne!(
            DocumentDigest::from_heads_and_metadata(&[a, b], b"meta"),
            DocumentDigest::from_heads_and_metadata(&[a, b], b"other")
        );
    }

    #[test]
    fn state_unit_codec_digest_verification_and_history_revision_from_digests() {
        block_on(async {
            let codec = DigestCodec;
            let key = SyncKey::Row {
                table: String::from("items"),
                row: Uuid::from_bytes([1; 16]),
            };
            let mut unit = SyncStateUnit::from_codec(&codec, key, vec![7; 64], vec![9; 16])
                .expect("build unit from codec");

            assert!(unit.verify_with_codec(&codec).expect("verify intact unit"));
            assert_eq!(
                history_revision(from_ref(&unit)),
                history_revision_from_digests([(&unit.key, unit.digest)])
            );
            unit.state[0] ^= 1;
            assert!(
                !unit
                    .verify_with_codec(&codec)
                    .expect("detect mutated state")
            );
            unit.state[0] ^= 1;
            unit.metadata[0] ^= 1;
            assert!(
                !unit
                    .verify_with_codec(&codec)
                    .expect("detect mutated metadata")
            );
        });
    }
}
