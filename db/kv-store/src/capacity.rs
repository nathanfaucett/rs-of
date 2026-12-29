use automerge::AutoCommit;
use btree::{BTreeError, BTreeResult};

/// Maximum UTF-8 bytes in one logical key.
pub const MAX_KEY_BYTES: usize = 4096;
/// Maximum uncompressed bytes in one native Automerge change.
pub const MAX_CHANGE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum uncompressed native history bytes for one Generation.
pub const MAX_HISTORY_BYTES: usize = 8 * 1024 * 1024;

const MAX_HISTORY_OPS: usize = 131_072;
const MAX_HISTORY_CHANGES: usize = 16_384;
const TOMBSTONE_ROOM: usize = 1024;

pub fn validate_key(key: &str) -> BTreeResult<()> {
    limit("key bytes", key.len(), MAX_KEY_BYTES)
}

pub fn validate_document(document: &mut AutoCommit, deleting: bool) -> BTreeResult<()> {
    let changes = document.get_changes(&[]);
    let history_limit = MAX_HISTORY_BYTES - if deleting { 0 } else { TOMBSTONE_ROOM };
    let operation_limit = MAX_HISTORY_OPS - usize::from(!deleting);
    let change_limit = MAX_HISTORY_CHANGES - usize::from(!deleting);
    limit("Generation changes", changes.len(), change_limit)?;
    let mut bytes = 0usize;
    let mut ops = 0usize;
    for change in changes {
        let size = change.raw_bytes().len();
        limit("change bytes", size, MAX_CHANGE_BYTES)?;
        bytes = bytes.saturating_add(size);
        ops = ops.saturating_add(change.len());
        limit("Generation history bytes", bytes, history_limit)?;
        limit("Generation operations", ops, operation_limit)?;
    }
    Ok(())
}

const fn limit(item: &'static str, size: usize, max: usize) -> BTreeResult<()> {
    if size > max {
        return Err(BTreeError::Capacity { item, max });
    }
    Ok(())
}
