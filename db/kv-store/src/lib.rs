mod capacity;
mod change_chunk;
mod document_id;

pub use capacity::{
    MAX_CHANGE_BYTES, MAX_HISTORY_BYTES, MAX_HISTORY_CHANGES, MAX_HISTORY_OPS, MAX_KEY_BYTES,
    MAX_MERGED_HISTORY_BYTES, MAX_MERGED_HISTORY_CHANGES, MAX_MERGED_HISTORY_OPS,
};
pub use change_chunk::declared_operations;
mod history;

pub use history::{ChangeApply, HistoryExport, KvHistorySummary, NativeChange};

mod read_snapshot;
mod store;
mod value_document;

pub use document_id::{decode_document_id, encode_document_id};

pub use read_snapshot::KvReadSnapshot;
pub use store::{
    KvInvalidation, KvStore, KvTransaction, TimestampProvider, committed_invalidations,
    tracks_commit_key,
};
pub use value_document::ValueState;

pub use btree_automerge::DocumentChangeKey;
