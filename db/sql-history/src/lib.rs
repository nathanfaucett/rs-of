#![no_std]

extern crate alloc;
#[cfg(all(
    feature = "native-stage",
    not(all(target_arch = "wasm32", target_os = "unknown"))
))]
extern crate std;

mod candidate;
mod codec;
mod duplex;
#[cfg(all(
    feature = "native-stage",
    not(all(target_arch = "wasm32", target_os = "unknown"))
))]
mod file_stage;
#[cfg(all(
    feature = "native-stage",
    not(all(target_arch = "wasm32", target_os = "unknown"))
))]
pub use file_stage::{FileSyncStage, FileSyncStageFactory};
mod pre_apply;
mod protocol;
mod scope;
mod selection;
pub use selection::SyncSelection;
mod session;
mod staging;
mod state;
mod transport;
mod wire;

pub use candidate::{SyncCandidateView, SyncRowView, SyncTableView, SyncValidationDirection};
pub use codec::{InspectedHistory, SyncRowCodec};
pub use protocol::{
    DeltaChunk, PROTOCOL_VERSION, PullSide, RangeCursor, RangeCursorScope, RowHeadAncestors,
    SelectionChunk, SelectionMode, StateChunk, SyncHello, SyncIncrementalChange, SyncMessage,
    SyncSnapshotRequest, TableDictionaryEntry, TableRangeDigest, WireRowSummary, WireTombstone,
    decode_frame, encode_frame,
};
pub use session::{
    MAX_PUBLICATION_RECEIPTS, RemoteDelta, SessionConfig, SyncError, SyncResult, SyncRole,
    apply_incremental_changes_for, apply_sync_state_batch_for, apply_sync_state_for,
    catalog_history_is_empty_for, check_history_publication_for, compare_publish_history_for,
    contains_sync_state_for, export_sync_state_bounded_for, export_sync_state_for,
    export_sync_state_keys_for, history_revision_for, history_revision_in_tx,
    initial_restore_tag_for, publish_initial_history_for, publish_local_history_for,
    replace_initial_restore_tag_checked_for, replace_initial_restore_tag_for,
    resolve_history_publication_for, restore_initial_history_for, save_sync_frontier_for,
    sync_frontier_for, sync_manifest_for, synchronize, synchronize_pull_delta,
    synchronize_pull_pinned, synchronize_pull_resumable_with_stage_factory,
    synchronize_pull_with_stage_factory, synchronize_resumable_with_stage_factory_checked,
    synchronize_selected_with_stage_factory_checked,
    synchronize_tables_with_stage_factory_candidate_validated_checked,
    synchronize_tables_with_stage_factory_checked,
    synchronize_tables_with_stage_factory_validated_checked, synchronize_with_stage_factory,
    synchronize_with_stage_factory_checked,
};
pub use staging::{LazySyncStage, MemorySyncStageFactory, SyncStage, SyncStageFactory};
pub use state::{
    HistoryPublication, HistoryRevision, StateDigest, SyncChangeId, SyncKey, SyncManifest,
    SyncStateUnit, history_revision, history_revision_from_digests,
};
pub use transport::{SyncReceiver, SyncSender, SyncTransport};
pub use wire::{
    DEFAULT_MAX_FRAME_BYTES, DEFAULT_MAX_SESSION_BYTES, DEFAULT_MAX_WORKING_SET_BYTES,
    MAX_APPLY_BATCH_BYTES, MAX_MESSAGE_BYTES, MIN_FRAME_BYTES, OUTER_TRANSPORT_FRAMING_OVERHEAD,
    canonical_key_cmp,
};

#[cfg(feature = "shared-stage")]
mod shared_stage;
#[cfg(feature = "shared-stage")]
pub use shared_stage::{NativeSyncStage, NativeSyncStageFactory};
