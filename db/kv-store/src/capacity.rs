use automerge::Change;
use btree::{BTreeError, BTreeResult};

use value::Value;

/// Maximum UTF-8 bytes in one logical key.
pub const MAX_KEY_BYTES: usize = 16 * 1024;
/// Maximum uncompressed bytes in one native Automerge change.
pub const MAX_CHANGE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum uncompressed native history bytes that local edits can retain for one Generation.
pub const MAX_HISTORY_BYTES: usize = 8 * 1024 * 1024;
/// Maximum native operations that local edits can retain for one Generation.
pub const MAX_HISTORY_OPS: usize = 131_072;
/// Maximum native changes that local edits can retain for one Generation.
pub const MAX_HISTORY_CHANGES: usize = 16_384;
/// Bounds for a Generation after it merges concurrent edits, or gets its Tombstone. Each is
/// sufficient for two full edit histories.
pub const MAX_MERGED_HISTORY_BYTES: usize = 2 * MAX_HISTORY_BYTES;
pub const MAX_MERGED_HISTORY_OPS: usize = 2 * MAX_HISTORY_OPS;
pub const MAX_MERGED_HISTORY_CHANGES: usize = 2 * MAX_HISTORY_CHANGES;
const TOMBSTONE_ROOM: usize = 1024;

pub const fn validate_key(key: &str) -> BTreeResult<()> {
    limit("key bytes", key.len(), MAX_KEY_BYTES)
}

pub const fn validate_value(value: &Value) -> BTreeResult<()> {
    match value {
        Value::Text(text) => limit("change bytes", text.len(), MAX_CHANGE_BYTES),
        Value::Blob(bytes) => limit("change bytes", bytes.len(), MAX_CHANGE_BYTES),
        _ => Ok(()),
    }
}

/// What adds history: a local live edit, or a merge or Tombstone that must stay possible after
/// two Replicas fill their histories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    Edit,
    Merge,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HistorySize {
    bytes: u32,
    ops: u32,
    changes: u32,
}

impl HistorySize {
    pub const BYTES: usize = 12;

    pub const fn decode(bytes: &[u8]) -> BTreeResult<Self> {
        let (fields, remainder) = bytes.as_chunks::<4>();
        let [bytes, ops, changes] = fields else {
            return Err(BTreeError::InvalidDocument);
        };
        if !remainder.is_empty() {
            return Err(BTreeError::InvalidDocument);
        }
        Ok(Self {
            bytes: u32::from_le_bytes(*bytes),
            ops: u32::from_le_bytes(*ops),
            changes: u32::from_le_bytes(*changes),
        })
    }

    pub fn encode(self) -> impl Iterator<Item = u8> {
        [self.bytes, self.ops, self.changes]
            .into_iter()
            .flat_map(u32::to_le_bytes)
    }

    pub fn with_changes(
        mut self,
        changes: &[Change],
        heads: usize,
        admission: Admission,
    ) -> BTreeResult<Self> {
        let (history_limit, operation_limit, change_limit) = match admission {
            // Keep room for the Tombstone of this history.
            Admission::Edit => (
                MAX_HISTORY_BYTES.saturating_sub(TOMBSTONE_ROOM + heads * 32),
                MAX_HISTORY_OPS - 1,
                MAX_HISTORY_CHANGES - 1,
            ),
            Admission::Merge => (
                MAX_MERGED_HISTORY_BYTES,
                MAX_MERGED_HISTORY_OPS,
                MAX_MERGED_HISTORY_CHANGES,
            ),
        };

        self.changes = increase(
            "Generation changes",
            self.changes,
            changes.len(),
            change_limit,
        )?;
        for change in changes {
            let bytes = change.raw_bytes().len();
            limit("change bytes", bytes, MAX_CHANGE_BYTES)?;
            self.bytes = increase("Generation history bytes", self.bytes, bytes, history_limit)?;
            self.ops = increase(
                "Generation operations",
                self.ops,
                change.len(),
                operation_limit,
            )?;
        }
        Ok(self)
    }
}

fn increase(item: &'static str, previous: u32, additional: usize, max: usize) -> BTreeResult<u32> {
    let total = (previous as usize).saturating_add(additional);
    limit(item, total, max)?;
    Ok(u32::try_from(total).expect("all history limits fit u32"))
}

pub const fn limit(item: &'static str, size: usize, max: usize) -> BTreeResult<()> {
    if size > max {
        return Err(BTreeError::Capacity { item, max });
    }
    Ok(())
}
