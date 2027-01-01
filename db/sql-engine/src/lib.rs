#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

mod bytes_table;

mod change;
mod codec;
mod document;
mod engine;

mod executor;

#[cfg(feature = "in-memory")]
mod in_memory;
mod index;
mod kernel;
#[cfg(feature = "in-memory")]
mod overlay;

mod row_table;
mod schema;
mod sql_transaction;
mod state_transfer;

pub use btree::CommitOrigin;
pub use bytes_table::{BytesTable, BytesTableTransaction};
pub use change::{Change, ChangeKey};
pub use codec::{MutationMode, RowCatalog, RowCodec};
pub use document::{
    DocumentChangeId, DocumentDigest, DocumentSummary, ExportedDelta, InspectedHistory,
    RowReconciler, RowStateView, RowSyncSummary, TableStateView,
};
pub use engine::{
    Engine, EngineError, EngineResult, EngineTransaction, MAX_ROW_HISTORY_BYTES,
    MAX_ROW_PAYLOAD_BYTES, RowWriteLimits, TimestampProvider,
};
pub use schema::{
    CatalogTable, ENGINE_INDEX_FIELDS_STORAGE, ENGINE_INDICES_STORAGE,
    ENGINE_INITIAL_RESTORE_STORAGE, ENGINE_PUBLISH_RECEIPTS_STORAGE, ENGINE_TABLE_FIELDS_STORAGE,
    ENGINE_TABLES_STORAGE, MAX_TABLE_NAME_BYTES, active_table_names, catalog_table_for_storage,
    is_local_metadata_storage, validate_row_id,
};
pub use uuid::Uuid;

#[cfg(feature = "in-memory")]
pub use in_memory::{InMemoryKernel, InMemoryKernelReadTransaction, InMemoryKernelTransaction};
#[cfg(feature = "std")]
pub use kernel::filter_sql_invalidations;
pub use kernel::{Kernel, ReadTransaction, WriteTransaction};

pub use row_table::{RowTable, encode_prefix, prefix_range};
pub use state_transfer::{MutationSummary, RowMutation};
