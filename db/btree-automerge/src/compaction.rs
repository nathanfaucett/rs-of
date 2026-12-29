use platform::{MaybeSend, MaybeSync};

use automerge::{AutoCommit, ChangeHash};
use btree::{BTreeResult, BTreeTransaction};
use futures::{StreamExt, pin_mut};
use sha2::{Digest, Sha256};

use crate::{DocumentChangeKey, DocumentId};

pub fn hash_hashes<I>(hashes: I) -> [u8; 32]
where
    I: IntoIterator<Item = [u8; 32]>,
{
    let mut sha256 = Sha256::new();
    for digest in hashes {
        sha256.update(digest);
    }
    let result = sha256.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&result);
    out
}

pub fn hash_heads<I>(heads: I) -> [u8; 32]
where
    I: IntoIterator<Item = ChangeHash>,
{
    hash_hashes(heads.into_iter().map(|head| head.0))
}

pub trait CompactionPolicy: MaybeSend + MaybeSync {
    fn should_compact(&self, delta_count: usize, delta_bytes: usize) -> bool;
}

#[derive(Clone, Debug)]
pub struct ThresholdPolicy {
    pub threshold_count: usize,
    pub threshold_bytes: usize,
}

impl ThresholdPolicy {
    pub const DEFAULT_COUNT: usize = 100;
    pub const DEFAULT_BYTES: usize = 1024 * 1024;
}

impl Default for ThresholdPolicy {
    fn default() -> Self {
        Self {
            threshold_count: Self::DEFAULT_COUNT,
            threshold_bytes: Self::DEFAULT_BYTES,
        }
    }
}

impl CompactionPolicy for ThresholdPolicy {
    fn should_compact(&self, delta_count: usize, delta_bytes: usize) -> bool {
        (self.threshold_count > 0 && delta_count >= self.threshold_count)
            || (self.threshold_bytes > 0 && delta_bytes >= self.threshold_bytes)
    }
}

/// Replaces a document's retained snapshot and incremental records with one snapshot.
/// Summary records and an already-matching snapshot key are preserved.
///
/// # Errors
///
/// Returns an error when reading, inserting, or removing storage entries fails.
pub async fn run_compaction<T>(
    tx: &mut T,
    doc_id: &DocumentId,
    compacted_doc: &mut AutoCommit,
) -> BTreeResult<usize>
where
    T: BTreeTransaction<DocumentChangeKey, Vec<u8>>,
{
    let existing_keys = document_keys(tx, doc_id).await?;
    let new_key =
        DocumentChangeKey::new_snapshot(doc_id.clone(), hash_heads(compacted_doc.get_heads()));
    let bytes = compacted_doc.save();
    let size = bytes.len();
    tx.insert(new_key.clone(), bytes).await?;
    for key in existing_keys {
        if key.r#type().is_summary() || key == new_key {
            continue;
        }
        tx.remove(&key).await?;
    }
    Ok(size)
}

async fn document_keys<T>(tx: &T, doc_id: &DocumentId) -> BTreeResult<Vec<DocumentChangeKey>>
where
    T: BTreeTransaction<DocumentChangeKey, Vec<u8>>,
{
    let entries = tx.range(DocumentChangeKey::range_for(doc_id));
    pin_mut!(entries);
    let mut keys = Vec::new();
    while let Some(entry) = entries.next().await {
        keys.push(entry?.0);
    }
    Ok(keys)
}
