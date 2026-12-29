use core::{
    cmp::Ordering,
    fmt,
    ops::{Bound, RangeBounds},
};

use btree::BTreeError;
use serde::{Deserialize, Serialize};

use crate::document_type::DocumentType;

pub type DocumentId = Vec<u8>;
pub type DocumentChangeHash = [u8; 32];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[repr(C)]
pub struct DocumentChangeKey {
    pub id: DocumentId,
    pub r#type: DocumentType,
    pub change_hash: DocumentChangeHash,
}

impl DocumentChangeKey {
    #[must_use]
    pub const fn new(
        id: DocumentId,
        r#type: DocumentType,
        change_hash: DocumentChangeHash,
    ) -> Self {
        Self {
            id,
            r#type,
            change_hash,
        }
    }

    #[must_use]
    pub const fn new_snapshot(id: DocumentId, change_hash: DocumentChangeHash) -> Self {
        Self::new(id, DocumentType::Snapshot, change_hash)
    }

    #[must_use]
    pub const fn new_incremental(id: DocumentId, change_hash: DocumentChangeHash) -> Self {
        Self::new(id, DocumentType::Incremental, change_hash)
    }

    #[must_use]
    pub const fn new_summary(id: DocumentId) -> Self {
        Self::new(id, DocumentType::Summary, [0; 32])
    }

    #[must_use]
    pub const fn id(&self) -> &DocumentId {
        &self.id
    }

    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        &self.id
    }

    #[must_use]
    pub const fn r#type(&self) -> DocumentType {
        self.r#type
    }

    #[must_use]
    pub const fn change_hash(&self) -> &DocumentChangeHash {
        &self.change_hash
    }

    #[must_use]
    pub fn encode_ordered(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.id.len() + 35);
        for byte in &self.id {
            if *byte == 0 {
                bytes.extend_from_slice(&[0, 255]);
            } else {
                bytes.push(*byte);
            }
        }
        bytes.extend_from_slice(&[0, 0, self.r#type as u8]);
        bytes.extend_from_slice(&self.change_hash);
        bytes
    }

    /// Decodes an ordered storage key.
    ///
    /// # Errors
    ///
    /// Returns `BTreeError::InvalidDocument` when the key is malformed.
    #[allow(
        clippy::map_err_ignore,
        reason = "all malformed key encodings have one stable error"
    )]
    pub fn decode_ordered(bytes: &[u8]) -> Result<Self, BTreeError> {
        let mut id = Vec::new();
        let mut index = 0;
        loop {
            match (bytes.get(index), bytes.get(index + 1)) {
                (Some(0), Some(0)) => {
                    index += 2;
                    break;
                }
                (Some(0), Some(255)) => {
                    id.push(0);
                    index += 2;
                }
                (Some(byte), _) => {
                    id.push(*byte);
                    index += 1;
                }
                _ => return Err(BTreeError::InvalidDocument),
            }
        }
        let r#type = match bytes.get(index) {
            Some(0) => DocumentType::Summary,
            Some(1) => DocumentType::Snapshot,
            Some(2) => DocumentType::Incremental,
            _ => return Err(BTreeError::InvalidDocument),
        };
        let hash: DocumentChangeHash = bytes
            .get(index + 1..)
            .ok_or(BTreeError::InvalidDocument)?
            .try_into()
            .map_err(|_| BTreeError::InvalidDocument)?;
        Ok(Self::new(id, r#type, hash))
    }

    #[must_use]
    pub const fn min_for_id(id: DocumentId) -> Self {
        Self {
            id,
            r#type: DocumentType::Summary,
            change_hash: [0u8; 32],
        }
    }

    #[must_use]
    pub const fn max_for_id(id: DocumentId) -> Self {
        Self {
            id,
            r#type: DocumentType::Incremental,
            change_hash: [255u8; 32],
        }
    }

    #[must_use]
    pub fn range_for(id: &DocumentId) -> impl RangeBounds<Self> + Clone {
        let start = Bound::Included(Self::min_for_id(id.clone()));
        let end = Bound::Included(Self::max_for_id(id.clone()));

        (start, end)
    }

    pub fn map_document_id_range<R>(range: R) -> impl RangeBounds<Self> + Clone
    where
        R: RangeBounds<DocumentId>,
    {
        let start = match range.start_bound() {
            Bound::Included(id) => Bound::Included(Self::min_for_id(id.clone())),
            Bound::Excluded(id) => Bound::Excluded(Self::max_for_id(id.clone())),
            Bound::Unbounded => Bound::Unbounded,
        };

        let end = match range.end_bound() {
            Bound::Included(id) => Bound::Included(Self::max_for_id(id.clone())),
            Bound::Excluded(id) => Bound::Excluded(Self::min_for_id(id.clone())),
            Bound::Unbounded => Bound::Unbounded,
        };

        (start, end)
    }
}

impl Ord for DocumentChangeKey {
    fn cmp(&self, other: &Self) -> Ordering {
        self.id
            .cmp(&other.id)
            .then_with(|| self.r#type.cmp(&other.r#type))
            .then_with(|| self.change_hash.cmp(&other.change_hash))
    }
}

impl PartialOrd for DocumentChangeKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for DocumentChangeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:x?}|{}|{:x?}", self.id, self.r#type, self.change_hash)
    }
}

#[cfg(test)]
mod tests {
    use super::{DocumentChangeKey, DocumentType};

    #[test]
    fn ordered_codec_round_trips_and_preserves_order() {
        assert_eq!(DocumentType::Summary as u8, 0);
        assert_eq!(DocumentType::Snapshot as u8, 1);
        assert_eq!(DocumentType::Incremental as u8, 2);
        assert_eq!(
            DocumentChangeKey::min_for_id(vec![1]),
            DocumentChangeKey::new(vec![1], DocumentType::Summary, [0; 32])
        );
        assert_eq!(
            DocumentChangeKey::max_for_id(vec![1]),
            DocumentChangeKey::new(vec![1], DocumentType::Incremental, [255; 32])
        );
        let keys = [
            DocumentChangeKey::new(vec![], DocumentType::Summary, [0; 32]),
            DocumentChangeKey::new(vec![0], DocumentType::Summary, [0; 32]),
            DocumentChangeKey::new(vec![0, 1], DocumentType::Summary, [0; 32]),
            DocumentChangeKey::new(vec![1], DocumentType::Summary, [0; 32]),
            DocumentChangeKey::new(vec![1], DocumentType::Snapshot, [0; 32]),
            DocumentChangeKey::new(vec![1], DocumentType::Incremental, [0; 32]),
            DocumentChangeKey::new(vec![1], DocumentType::Incremental, [1; 32]),
        ];
        for pair in keys.windows(2) {
            assert_eq!(
                pair[0].cmp(&pair[1]),
                pair[0].encode_ordered().cmp(&pair[1].encode_ordered())
            );
            assert_eq!(
                DocumentChangeKey::decode_ordered(&pair[0].encode_ordered())
                    .expect("ordered key decodes"),
                pair[0]
            );
        }
        assert_eq!(
            DocumentChangeKey::decode_ordered(&keys[6].encode_ordered())
                .expect("last ordered key decodes"),
            keys[6]
        );
    }

    #[test]
    fn ordered_codec_rejects_malformed_bytes() {
        for bytes in [vec![], vec![0], vec![0, 1], vec![0, 0, 3], vec![0, 0, 0]] {
            DocumentChangeKey::decode_ordered(&bytes).unwrap_err();
        }
    }
}
