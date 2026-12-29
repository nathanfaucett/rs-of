mod capacity;
mod document_id;

pub use capacity::{MAX_CHANGE_BYTES, MAX_HISTORY_BYTES, MAX_KEY_BYTES};
mod history;

pub use history::{ChangeApply, ChangeSummary, KvHistory, KvHistoryInventory, NativeChange};

mod store;
mod value_document;

pub use document_id::{decode_document_id, encode_document_id};

pub use store::{KvInvalidation, KvStore, KvTransaction, TimestampProvider};
pub use value_document::ValueState;

pub use btree_automerge::DocumentChangeKey;
