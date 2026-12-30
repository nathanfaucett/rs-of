use core::{
    array::from_fn, cmp::Ordering, convert::Infallible, fmt::Display, future::ready, mem::take,
    ops::DerefMut, pin::Pin, slice::from_ref,
};

use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    sync::Arc,
    vec,
    vec::Vec,
};

use engine::{
    DocumentDigest, ENGINE_INDEX_FIELDS_STORAGE, ENGINE_INDICES_STORAGE,
    ENGINE_INITIAL_RESTORE_STORAGE, ENGINE_PUBLISH_RECEIPTS_STORAGE, ENGINE_TABLE_FIELDS_STORAGE,
    ENGINE_TABLES_STORAGE, Engine, EngineError, ExportedDelta, Kernel, MAX_ROW_HISTORY_BYTES,
    MutationSummary, ReadTransaction, RowMutation, RowSyncSummary, Uuid, WriteTransaction,
    active_table_names, catalog_table_for_storage, validate_row_id,
};
use futures::{StreamExt, future::try_join, pin_mut};
use platform::{BoxFuture, MaybeSend, MaybeSync};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use value::Value;

use crate::candidate::{CandidateValidator, read_candidate_view};
use crate::pre_apply::{ApplyError, Check, CheckFuture, check_apply, commit_apply};
use crate::scope::TableScope;
use crate::wire::{
    DEFAULT_MAX_FRAME_BYTES, DEFAULT_MAX_SESSION_BYTES, DEFAULT_MAX_WORKING_SET_BYTES,
    DeltaChunkReassembler, DirectTransportReceiver, DirectTransportSender, MAX_ANCESTOR_HASHES,
    MAX_APPLY_BATCH_BYTES, MAX_MESSAGE_BYTES, MIN_FRAME_BYTES, ReceiveBudget, SUB_BUCKET_THRESHOLD,
    StateChunkReassembler, TableDictReader, TableDictWriter, batch_frames, canonical_key_cmp,
    catalog_order, chunk_delta, chunk_state_unit, partition_range_buckets, range_digest,
    send_abort, send_message, send_message_on,
};
use crate::{
    HistoryPublication, HistoryRevision, LazySyncStage, MemorySyncStageFactory, PROTOCOL_VERSION,
    RangeCursor, RowHeadAncestors, SelectionChunk, SelectionMode, StateDigest, SyncCandidateView,
    SyncChangeId, SyncHello, SyncIncrementalChange, SyncKey, SyncManifest, SyncMessage,
    SyncReceiver, SyncRowCodec, SyncSelection, SyncSender, SyncSnapshotRequest, SyncStage,
    SyncStageFactory, SyncStateUnit, SyncTransport, SyncValidationDirection, TableRangeDigest,
    WireRowSummary, WireTombstone, history_revision_from_digests,
};

#[inline(never)]
fn sync_stage<F: Future>(make: impl FnOnce() -> F) -> Pin<Box<F>> {
    Box::pin(make())
}

const MAX_CATALOG_LOOKUP_BYTES: usize = DEFAULT_MAX_SESSION_BYTES;
const DEFAULT_MAX_PAGE_ROWS: usize = 2048;
const DEFAULT_MAX_PAGE_BYTES: usize = 4 * 1024 * 1024;
const CATALOG_TABLES: [&str; 4] = [
    ENGINE_TABLES_STORAGE,
    ENGINE_TABLE_FIELDS_STORAGE,
    ENGINE_INDICES_STORAGE,
    ENGINE_INDEX_FIELDS_STORAGE,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncRole {
    Initiator,
    Responder,
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_field_names,
    reason = "SessionConfig fields represent explicit upper bounds prefixed with max_"
)]
pub struct SessionConfig {
    pub max_units_per_frame: usize,
    pub max_session_bytes: usize,
    pub max_frame_bytes: usize,
    pub max_working_set_bytes: usize,
    pub max_row_history_bytes: usize,
    pub max_page_rows: usize,
    pub max_page_bytes: usize,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            max_units_per_frame: 64,
            max_session_bytes: DEFAULT_MAX_SESSION_BYTES,
            max_frame_bytes: DEFAULT_MAX_FRAME_BYTES,
            max_working_set_bytes: DEFAULT_MAX_WORKING_SET_BYTES,
            max_row_history_bytes: MAX_ROW_HISTORY_BYTES,
            max_page_rows: DEFAULT_MAX_PAGE_ROWS,
            max_page_bytes: DEFAULT_MAX_PAGE_BYTES,
        }
    }
}

impl SessionConfig {
    const fn validate(&self) -> bool {
        self.max_units_per_frame > 0
            && self.max_session_bytes > 0
            && self.max_frame_bytes >= MIN_FRAME_BYTES
            && self.max_frame_bytes <= MAX_MESSAGE_BYTES
            && self.max_working_set_bytes > 0
            && self.max_row_history_bytes > 0
            && self.max_page_rows > 0
            && self.max_page_bytes > 0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyncResult {
    pub received_units: usize,
    pub sent_units: usize,
    pub received_changes: usize,
    pub sent_changes: usize,
    pub received_snapshots: usize,
    pub sent_snapshots: usize,
    pub received_tombstones: usize,
    pub sent_tombstones: usize,
    pub pages_completed: usize,
    pub completed: bool,
}

impl Default for SyncResult {
    fn default() -> Self {
        Self {
            received_units: 0,
            sent_units: 0,
            received_changes: 0,
            sent_changes: 0,
            received_snapshots: 0,
            sent_snapshots: 0,
            received_tombstones: 0,
            sent_tombstones: 0,
            pages_completed: 0,
            completed: true,
        }
    }
}

#[derive(Debug, Error)]
pub enum SyncError<E> {
    #[error("pre-apply check failed: {0}")]
    PreApply(String),

    #[error("destination already has retained history")]
    DestinationHasHistory,

    #[error("destination history revision changed")]
    DestinationChanged,

    #[error("publication operation already used; check its receipt")]
    PublicationAlreadyUsed,

    #[error("engine error: {0}")]
    Engine(#[from] EngineError),

    #[error("transport error: {0}")]
    Transport(E),

    #[error("sync staging error: {0}")]
    Staging(String),

    #[error("invalid session configuration")]
    InvalidConfiguration,

    #[error("protocol codec error: {0}")]
    Protocol(String),

    #[error("sync message size {size} exceeds {max} bytes")]
    MessageTooLarge { size: usize, max: usize },

    #[error("sync message item count {count} exceeds {max}")]
    MessageTooManyItems { count: usize, max: usize },

    #[error("sync session payload size {size} exceeds {max} bytes")]
    SessionTooLarge { size: usize, max: usize },

    #[error("incompatible protocol version: {0}")]
    IncompatibleProtocol(u16),

    #[error("unexpected sync message")]
    UnexpectedMessage,

    #[error("remote sync aborted: {0}")]
    RemoteAbort(String),
}

/// Synchronizes two engines using an in-memory stage factory.
///
/// # Errors
///
/// Returns an error for configuration, transport, protocol, staging, or engine failure.
pub async fn synchronize<K, R, T>(
    engine: &Engine<K, R>,
    transport: &mut T,
    config: &SessionConfig,
    role: SyncRole,
) -> Result<SyncResult, SyncError<T::Error>>
where
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let factory =
        MemorySyncStageFactory::new(config.max_working_set_bytes.min(config.max_session_bytes));
    synchronize_with_stage_factory(engine, transport, config, role, &factory).await
}

/// Synchronizes two engines using the provided stage factory.
///
/// # Errors
///
/// Returns an error for configuration, transport, protocol, staging, or engine failure.
pub async fn synchronize_with_stage_factory<K, R, T, F>(
    engine: &Engine<K, R>,
    transport: &mut T,
    config: &SessionConfig,
    role: SyncRole,
    stage_factory: &F,
) -> Result<SyncResult, SyncError<T::Error>>
where
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
    F: SyncStageFactory,
    F::Stage: 'static,
{
    synchronize_with_stage_factory_checked(engine, transport, config, role, stage_factory, || {
        ready(Ok(()))
    })
    .await
}

/// Synchronizes two engines using the provided stage factory and pre-apply check.
///
/// # Errors
///
/// Returns an error for configuration, transport, protocol, staging, admission, or engine failure.
pub async fn synchronize_with_stage_factory_checked<K, R, T, F, Q, U>(
    engine: &Engine<K, R>,
    transport: &mut T,
    config: &SessionConfig,
    role: SyncRole,
    stage_factory: &F,
    check: Q,
) -> Result<SyncResult, SyncError<T::Error>>
where
    Q: FnMut() -> U + MaybeSend,
    U: Future<Output = Result<(), String>> + MaybeSend,
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
    F: SyncStageFactory,
    F::Stage: 'static,
{
    sync_stage(|| {
        synchronize_scoped(
            engine,
            None,
            transport,
            config,
            role,
            stage_factory,
            check,
            None,
            None,
            None,
            false,
            None,
            ReceiveBudget::new(config),
        )
    })
    .await
}

/// Synchronizes selected history across resumable pages and sessions.
///
/// # Errors
///
/// Returns an error for configuration, transport, protocol, staging, admission, or engine failure.
#[allow(
    clippy::too_many_arguments,
    reason = "resumable sync keeps explicit cursor, selection, and admission check"
)]
pub async fn synchronize_resumable_with_stage_factory_checked<K, R, T, F, Q, U>(
    engine: &Engine<K, R>,
    transport: &mut T,
    config: &SessionConfig,
    role: SyncRole,
    stage_factory: &F,
    selection: SyncSelection,
    cursor: &mut RangeCursor,
    check: Q,
) -> Result<SyncResult, SyncError<T::Error>>
where
    Q: FnMut() -> U + MaybeSend,
    U: Future<Output = Result<(), String>> + MaybeSend,
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
    F: SyncStageFactory,
    F::Stage: 'static,
{
    sync_stage(|| {
        synchronize_scoped(
            engine,
            None,
            transport,
            config,
            role,
            stage_factory,
            check,
            None,
            Some(selection),
            Some(cursor),
            false,
            None,
            ReceiveBudget::new(config),
        )
    })
    .await
}

/// Runs a pull-only synchronization session using the provided stage factory.
///
/// # Errors
///
/// Returns an error for configuration, transport, protocol, staging, or engine failure.
pub async fn synchronize_pull_with_stage_factory<K, R, T, F>(
    engine: &Engine<K, R>,
    transport: &mut T,
    config: &SessionConfig,
    role: SyncRole,
    stage_factory: &F,
) -> Result<SyncResult, SyncError<T::Error>>
where
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
    F: SyncStageFactory,
    F::Stage: 'static,
{
    sync_stage(|| {
        synchronize_scoped(
            engine,
            None,
            transport,
            config,
            role,
            stage_factory,
            || ready(Ok(())),
            None,
            None,
            None,
            true,
            None,
            ReceiveBudget::new(config),
        )
    })
    .await
}

/// Runs a resumable pull-only synchronization session using the provided stage factory.
///
/// # Errors
///
/// Returns an error for configuration, transport, protocol, staging, or engine failure.
pub async fn synchronize_pull_resumable_with_stage_factory<K, R, T, F>(
    engine: &Engine<K, R>,
    transport: &mut T,
    config: &SessionConfig,
    role: SyncRole,
    stage_factory: &F,
    selection: Option<SyncSelection>,
    cursor: &mut RangeCursor,
) -> Result<SyncResult, SyncError<T::Error>>
where
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
    F: SyncStageFactory,
    F::Stage: 'static,
{
    sync_stage(|| {
        synchronize_scoped(
            engine,
            None,
            transport,
            config,
            role,
            stage_factory,
            || ready(Ok(())),
            None,
            selection,
            Some(cursor),
            true,
            None,
            ReceiveBudget::new(config),
        )
    })
    .await
}

/// Serves a pinned read transaction using v10 pull streaming.
///
/// # Errors
///
/// Returns an error for transport, protocol, configuration, or engine failure.
pub async fn synchronize_pull_pinned<K, R, T>(
    engine: &Engine<K, R>,
    pinned_tx: &K::ReadTransaction,
    transport: &mut T,
    config: &SessionConfig,
    selection: Option<SyncSelection>,
    cursor: Option<&mut RangeCursor>,
) -> Result<SyncResult, SyncError<T::Error>>
where
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let factory =
        MemorySyncStageFactory::new(config.max_working_set_bytes.min(config.max_session_bytes));
    sync_stage(|| {
        synchronize_scoped(
            engine,
            Some(pinned_tx),
            transport,
            config,
            SyncRole::Responder,
            &factory,
            || ready(Ok(())),
            None,
            selection,
            cursor,
            true,
            None,
            ReceiveBudget::new(config),
        )
    })
    .await
}

/// The difference between a local replica and a pinned peer snapshot.
#[derive(Debug, Default)]
pub struct RemoteDelta {
    /// The peer's complete state of every row that is new or differs from the local row.
    pub units: BTreeMap<SyncKey, SyncStateUnit>,
    /// Local rows that the peer does not have.
    pub absent: BTreeSet<SyncKey>,
}

impl RemoteDelta {
    async fn drain(&mut self, stage: &mut impl SyncStage) -> Result<(), EngineError> {
        while let Some(record) = stage
            .next_record()
            .await
            .map_err(|error| EngineError::custom(error.to_string()))?
        {
            let StagedRecord::State(unit) = postcard::from_bytes(&record)
                .map_err(|error| EngineError::custom(error.to_string()))?
            else {
                return Err(EngineError::custom(
                    "Expected a row snapshot in a delta pull",
                ));
            };
            validate_row_addresses(from_ref(&unit), &[])?;
            self.units.insert(unit.key.clone(), unit);
        }
        Ok(())
    }
}

/// Pulls only the rows that differ from a peer that serves a pinned snapshot.
/// `engine` is read, never written.
///
/// One session is bounded. Adds its rows to `delta` and advances `cursor`; repeat with a new
/// session until `cursor.complete`.
///
/// # Errors
///
/// Returns an error for configuration, transport, protocol, staging, or engine failure.
pub async fn synchronize_pull_delta<K, R, T>(
    engine: &Engine<K, R>,
    transport: &mut T,
    config: &SessionConfig,
    selection: Option<SyncSelection>,
    cursor: &mut RangeCursor,
    delta: &mut RemoteDelta,
) -> Result<(), SyncError<T::Error>>
where
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let factory =
        MemorySyncStageFactory::new(config.max_working_set_bytes.min(config.max_session_bytes));
    sync_stage(|| {
        synchronize_scoped(
            engine,
            None,
            transport,
            config,
            SyncRole::Initiator,
            &factory,
            || ready(Ok(())),
            None,
            selection,
            Some(cursor),
            true,
            Some(&mut *delta),
            ReceiveBudget::new(config),
        )
    })
    .await?;
    delta.absent.retain(|key| !delta.units.contains_key(key));
    Ok(())
}

/// Serves a previously captured immutable snapshot without importing it into another engine.
///
/// # Errors
///
/// Returns an error for invalid history, transport, protocol, or session limits.
#[allow(
    clippy::too_many_lines,
    reason = "standalone snapshot pull mirrors v10 wire phases directly"
)]
pub async fn synchronize_pull_snapshot<T>(
    units: Vec<SyncStateUnit>,
    transport: &mut T,
    config: &SessionConfig,
) -> Result<SyncResult, SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    if !config.validate() {
        return Err(SyncError::InvalidConfiguration);
    }
    validate_state_batch_nonempty(&units)?;
    validate_row_addresses(&units, &[])?;
    let mut by_table: BTreeMap<String, Vec<SyncStateUnit>> = BTreeMap::new();
    for unit in units {
        let SyncKey::Row { table, .. } = &unit.key;
        by_table.entry(table.clone()).or_default().push(unit);
    }
    let mut tables: Vec<String> = by_table.keys().cloned().collect();
    tables.sort_by(|a, b| {
        catalog_order(a)
            .cmp(&catalog_order(b))
            .then_with(|| a.cmp(b))
    });
    let mut entries_by_table: BTreeMap<String, Vec<RowSyncSummary>> = BTreeMap::new();
    let mut units_by_key: BTreeMap<SyncKey, SyncStateUnit> = BTreeMap::new();
    for table in &tables {
        let mut table_units = by_table.remove(table).unwrap_or_default();
        table_units.sort_by(|a, b| canonical_key_cmp(&a.key, &b.key));
        let mut summaries = Vec::with_capacity(table_units.len());
        for unit in table_units {
            let SyncKey::Row { row, .. } = unit.key;
            let metadata_digest = DocumentDigest::from_metadata(&unit.metadata);
            summaries.push(RowSyncSummary {
                row,
                digest: unit.digest,
                heads: Vec::new(),
                metadata_digest,
                deleted: unit.state.is_empty() && !unit.metadata.is_empty(),
                retained_bytes: unit.state.len().saturating_add(unit.metadata.len()) as u64,
            });
            units_by_key.insert(unit.key.clone(), unit);
        }
        entries_by_table.insert(table.clone(), summaries);
    }
    let catalog_digest = catalog_digest_from_map(&entries_by_table);
    let mut budget = ReceiveBudget::new(config);
    let local_hello = SyncHello {
        protocol_version: PROTOCOL_VERSION,
        max_frame_bytes: u32::try_from(config.max_frame_bytes.min(MAX_MESSAGE_BYTES))
            .unwrap_or(u32::MAX),
        selection_mode: SelectionMode::All,
        resumable: false,
        cursor: None,
        catalog_digest,
    };
    let remote_hello =
        exchange_hello(transport, SyncRole::Responder, &local_hello, &mut budget).await?;
    if remote_hello.selection_mode != SelectionMode::All {
        send_abort(
            transport,
            config.max_frame_bytes,
            String::from("snapshot pull requires SelectionMode::All"),
        )
        .await;
        return Err(SyncError::UnexpectedMessage);
    }
    let max_frame = config
        .max_frame_bytes
        .min(MAX_MESSAGE_BYTES)
        .min(remote_hello.max_frame_bytes as usize);
    budget.set_max_frame_bytes(max_frame);
    let max_units = config.max_units_per_frame;
    let mut dict = TableDictWriter::default();
    let mut level0 = Vec::new();
    for table in &tables {
        let rows = &entries_by_table[table];
        if rows.is_empty() {
            continue;
        }
        let id = dict.intern(table).map_err(SyncError::Protocol)?;
        level0.push(TableRangeDigest {
            table_id: id,
            start: rows[0].row,
            end: rows[rows.len() - 1].row,
            count: u32::try_from(rows.len()).unwrap_or(u32::MAX),
            digest: range_digest(rows),
        });
    }
    let mut remote_reader = TableDictReader::default();
    let _remote_level0 =
        receive_level0(transport, &mut remote_reader, max_units, &mut budget).await?;
    let mut sent_wire_total = 0usize;
    let dict_entries = dict.take_pending();
    if !dict_entries.is_empty() {
        for frame in batch_frames(
            &dict_entries,
            max_units,
            max_frame,
            SyncMessage::TableDictionary,
        )
        .map_err(SyncError::Protocol)?
        {
            sent_wire_total =
                sent_wire_total.saturating_add(send_message(transport, max_frame, &frame).await?);
        }
    }
    if !level0.is_empty() {
        for frame in batch_frames(&level0, max_units, max_frame, |entries| {
            SyncMessage::TableRangeDigests { level: 0, entries }
        })
        .map_err(SyncError::Protocol)?
        {
            sent_wire_total =
                sent_wire_total.saturating_add(send_message(transport, max_frame, &frame).await?);
        }
    }
    sent_wire_total = sent_wire_total.saturating_add(
        send_message(
            transport,
            max_frame,
            &SyncMessage::RangeDigestsEnd {
                page_end: None,
                has_more: false,
            },
        )
        .await?,
    );
    let _remote_l1 = receive_level1(transport, &mut remote_reader, max_units, &mut budget).await?;
    sent_wire_total = sent_wire_total
        .saturating_add(send_message(transport, max_frame, &SyncMessage::PhaseEnd).await?);
    let _remote_summaries =
        receive_row_summaries(transport, &mut remote_reader, max_units, None, &mut budget).await?;
    sent_wire_total = sent_wire_total
        .saturating_add(send_message(transport, max_frame, &SyncMessage::PhaseEnd).await?);

    let mut planned_items: Vec<PlannedItem> = units_by_key
        .values()
        .map(|unit| {
            let SyncKey::Row { table, row } = &unit.key;
            if unit.state.is_empty() && !unit.metadata.is_empty() {
                PlannedItem::Tombstone {
                    table: table.clone(),
                    row: *row,
                    digest: unit.digest,
                    metadata: unit.metadata.clone(),
                }
            } else {
                PlannedItem::Snapshot {
                    table: table.clone(),
                    row: *row,
                    digest: unit.digest,
                    state: unit.state.clone(),
                    metadata: unit.metadata.clone(),
                }
            }
        })
        .collect();
    planned_items.sort_by(|left, right| {
        let (lt, lr, lk) = item_sort_key(left);
        let (rt, rr, rk) = item_sort_key(right);
        catalog_order(lt)
            .cmp(&catalog_order(rt))
            .then_with(|| lt.cmp(rt))
            .then_with(|| lr.cmp(rr))
            .then_with(|| lk.cmp(&rk))
    });
    let mut send_dict = TableDictWriter::default();
    let send_res = if let Some((tx_half, rx_half)) = transport.split_duplex() {
        try_join(
            send_planned_items(
                tx_half,
                &planned_items,
                &mut send_dict,
                max_units,
                max_frame,
                config.max_session_bytes,
                sent_wire_total,
            ),
            receive_pull_phase_end(rx_half, max_units, &mut budget),
        )
        .await
    } else {
        let r = receive_pull_phase_end(
            &mut DirectTransportReceiver(transport),
            max_units,
            &mut budget,
        )
        .await;
        match r {
            Ok(()) => send_planned_items(
                &mut DirectTransportSender(transport),
                &planned_items,
                &mut send_dict,
                max_units,
                max_frame,
                config.max_session_bytes,
                sent_wire_total,
            )
            .await
            .map(|s| (s, ())),
            Err(e) => Err(e),
        }
    };
    let (send_counts, ()) = match send_res {
        Ok(pair) => pair,
        Err(err) => {
            if !matches!(err, SyncError::Transport(_) | SyncError::RemoteAbort(_)) {
                send_abort(transport, max_frame, err.to_string()).await;
            }
            return Err(err);
        }
    };
    sent_wire_total = sent_wire_total.saturating_add(send_counts.wire_bytes);

    let remote_requests = receive_snapshot_requests(transport, max_units, &mut budget).await?;
    sent_wire_total = sent_wire_total
        .saturating_add(send_snapshot_requests(transport, &[], max_units, max_frame).await?);

    let mut recovery_items = Vec::with_capacity(remote_requests.len());
    for (table, row) in remote_requests {
        let key = SyncKey::Row { table, row };
        let Some(unit) = units_by_key.get(&key) else {
            let err = SyncError::Protocol(String::from("requested snapshot missing"));
            send_abort(transport, max_frame, err.to_string()).await;
            return Err(err);
        };
        let SyncKey::Row { table, row } = &unit.key;
        if unit.state.is_empty() && !unit.metadata.is_empty() {
            recovery_items.push(PlannedItem::Tombstone {
                table: table.clone(),
                row: *row,
                digest: unit.digest,
                metadata: unit.metadata.clone(),
            });
        } else {
            recovery_items.push(PlannedItem::Snapshot {
                table: table.clone(),
                row: *row,
                digest: unit.digest,
                state: unit.state.clone(),
                metadata: unit.metadata.clone(),
            });
        }
    }
    let mut rec_dict = TableDictWriter::default();
    let rec_res = if let Some((tx_half, rx_half)) = transport.split_duplex() {
        try_join(
            send_planned_items(
                tx_half,
                &recovery_items,
                &mut rec_dict,
                max_units,
                max_frame,
                config.max_session_bytes,
                sent_wire_total,
            ),
            receive_pull_phase_end(rx_half, max_units, &mut budget),
        )
        .await
    } else {
        let r = receive_pull_phase_end(
            &mut DirectTransportReceiver(transport),
            max_units,
            &mut budget,
        )
        .await;
        match r {
            Ok(()) => send_planned_items(
                &mut DirectTransportSender(transport),
                &recovery_items,
                &mut rec_dict,
                max_units,
                max_frame,
                config.max_session_bytes,
                sent_wire_total,
            )
            .await
            .map(|s| (s, ())),
            Err(e) => Err(e),
        }
    };
    let (rec_counts, ()) = match rec_res {
        Ok(pair) => pair,
        Err(err) => {
            if !matches!(err, SyncError::Transport(_) | SyncError::RemoteAbort(_)) {
                send_abort(transport, max_frame, err.to_string()).await;
            }
            return Err(err);
        }
    };

    let done = receive_done_or_phase(transport, &mut budget).await?;
    if done != SyncMessage::Done {
        return Err(SyncError::UnexpectedMessage);
    }
    send_message(transport, max_frame, &SyncMessage::Done).await?;
    let sent_snapshots = send_counts.snapshots + rec_counts.snapshots;
    let sent_tombstones = send_counts.tombstones + rec_counts.tombstones;
    Ok(SyncResult {
        sent_units: sent_snapshots + sent_tombstones,
        sent_snapshots,
        sent_tombstones,
        pages_completed: 1,
        completed: true,
        ..SyncResult::default()
    })
}

/// Synchronizes selected tables and rows with pre-apply checks.
///
/// # Errors
///
/// Returns an error for configuration, transport, protocol, staging, admission, or engine failure.
#[allow(
    clippy::too_many_arguments,
    reason = "sync orchestration keeps protocol inputs explicit"
)]
pub async fn synchronize_selected_with_stage_factory_checked<K, R, T, F, Q, U>(
    engine: &Engine<K, R>,
    transport: &mut T,
    config: &SessionConfig,
    role: SyncRole,
    stage_factory: &F,
    selection: SyncSelection,
    check: Q,
) -> Result<SyncResult, SyncError<T::Error>>
where
    Q: FnMut() -> U + MaybeSend,
    U: Future<Output = Result<(), String>> + MaybeSend,
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
    F: SyncStageFactory,
    F::Stage: 'static,
{
    sync_stage(|| {
        synchronize_scoped(
            engine,
            None,
            transport,
            config,
            role,
            stage_factory,
            check,
            None,
            Some(selection),
            None,
            false,
            None,
            ReceiveBudget::new(config),
        )
    })
    .await
}

/// Synchronizes a fixed table scope with pre-apply checks.
///
/// # Errors
///
/// Returns an error for configuration, transport, protocol, staging, admission, or engine failure.
#[allow(
    clippy::too_many_arguments,
    reason = "sync orchestration keeps protocol inputs explicit"
)]
pub async fn synchronize_tables_with_stage_factory_checked<K, R, T, F, Q, U>(
    engine: &Engine<K, R>,
    transport: &mut T,
    config: &SessionConfig,
    role: SyncRole,
    stage_factory: &F,
    tables: &[&str],
    check: Q,
) -> Result<SyncResult, SyncError<T::Error>>
where
    Q: FnMut() -> U + MaybeSend,
    U: Future<Output = Result<(), String>> + MaybeSend,
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
    F: SyncStageFactory,
    F::Stage: 'static,
{
    synchronize_tables_with_stage_factory_validated_checked(
        engine,
        transport,
        config,
        role,
        stage_factory,
        tables,
        |_, _, _| Ok(()),
        check,
    )
    .await
}

/// Synchronizes a fixed table scope with value validation and pre-apply checks.
///
/// # Errors
///
/// Returns an error for configuration, transport, protocol, staging, validation, admission, or engine failure.
#[allow(
    clippy::too_many_arguments,
    reason = "sync orchestration keeps protocol inputs explicit"
)]
pub async fn synchronize_tables_with_stage_factory_validated_checked<K, R, T, F, V, Q, U>(
    engine: &Engine<K, R>,
    transport: &mut T,
    config: &SessionConfig,
    role: SyncRole,
    stage_factory: &F,
    tables: &[&str],
    validate: V,
    check: Q,
) -> Result<SyncResult, SyncError<T::Error>>
where
    V: Fn(&str, &str, &Value) -> Result<(), String> + MaybeSend + MaybeSync,
    Q: FnMut() -> U + MaybeSend,
    U: Future<Output = Result<(), String>> + MaybeSend,
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
    F: SyncStageFactory,
    F::Stage: 'static,
{
    sync_stage(|| {
        synchronize_tables_validators_checked(
            engine,
            transport,
            config,
            role,
            stage_factory,
            tables,
            validate,
            None,
            check,
        )
    })
    .await
}

/// Synchronizes a fixed table scope with value and candidate validation plus pre-apply checks.
///
/// # Errors
///
/// Returns an error for configuration, transport, protocol, staging, validation, admission, or engine failure.
#[allow(
    clippy::too_many_arguments,
    reason = "sync orchestration keeps protocol inputs explicit"
)]
pub async fn synchronize_tables_with_stage_factory_candidate_validated_checked<
    K,
    R,
    T,
    F,
    V,
    C,
    Q,
    U,
>(
    engine: &Engine<K, R>,
    transport: &mut T,
    config: &SessionConfig,
    role: SyncRole,
    stage_factory: &F,
    tables: &[&str],
    validate: V,
    validate_candidate: C,
    check: Q,
) -> Result<SyncResult, SyncError<T::Error>>
where
    V: Fn(&str, &str, &Value) -> Result<(), String> + MaybeSend + MaybeSync,
    C: Fn(&SyncCandidateView) -> Result<(), String> + MaybeSend + MaybeSync,
    Q: FnMut() -> U + MaybeSend,
    U: Future<Output = Result<(), String>> + MaybeSend,
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
    F: SyncStageFactory,
    F::Stage: 'static,
{
    sync_stage(|| {
        synchronize_tables_validators_checked(
            engine,
            transport,
            config,
            role,
            stage_factory,
            tables,
            validate,
            Some(&validate_candidate),
            check,
        )
    })
    .await
}

#[allow(
    clippy::too_many_arguments,
    reason = "sync orchestration keeps protocol inputs explicit"
)]
async fn synchronize_tables_validators_checked<K, R, T, F, V, Q, U>(
    engine: &Engine<K, R>,
    transport: &mut T,
    config: &SessionConfig,
    role: SyncRole,
    stage_factory: &F,
    tables: &[&str],
    validate: V,
    validate_candidate: Option<&CandidateValidator<'_>>,
    check: Q,
) -> Result<SyncResult, SyncError<T::Error>>
where
    V: Fn(&str, &str, &Value) -> Result<(), String> + MaybeSend + MaybeSync,
    Q: FnMut() -> U + MaybeSend,
    U: Future<Output = Result<(), String>> + MaybeSend,
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
    F: SyncStageFactory,
    F::Stage: 'static,
{
    if !config.validate() {
        return Err(SyncError::InvalidConfiguration);
    }
    let mut scope = sync_stage(|| TableScope::new(engine, tables, &validate)).await?;
    scope.validate_candidate = validate_candidate;
    let frame =
        postcard::to_allocvec(&scope.names).map_err(|e| SyncError::Protocol(e.to_string()))?;
    if frame.len() > MAX_MESSAGE_BYTES {
        return Err(SyncError::InvalidConfiguration);
    }
    let remote = match role {
        SyncRole::Initiator => {
            transport.send(frame).await.map_err(SyncError::Transport)?;
            transport.receive().await.map_err(SyncError::Transport)?
        }
        SyncRole::Responder => {
            let remote = transport.receive().await.map_err(SyncError::Transport)?;
            transport.send(frame).await.map_err(SyncError::Transport)?;
            remote
        }
    };
    if remote.len() > MAX_MESSAGE_BYTES {
        return Err(SyncError::InvalidConfiguration);
    }
    let (names, remaining): (Vec<String>, _) =
        postcard::take_from_bytes(&remote).map_err(|e| SyncError::Protocol(e.to_string()))?;
    if !remaining.is_empty() {
        return Err(SyncError::Protocol(String::from(
            "trailing bytes in table scope",
        )));
    }
    if names != scope.names {
        return Err(SyncError::Protocol(String::from("table scopes differ")));
    }

    sync_stage(|| {
        synchronize_scoped(
            engine,
            None,
            transport,
            config,
            role,
            stage_factory,
            check,
            Some(scope),
            None,
            None,
            false,
            None,
            ReceiveBudget::new(config),
        )
    })
    .await
}

fn unexpected_or_abort<E>(message: SyncMessage) -> SyncError<E> {
    match message {
        SyncMessage::Abort(reason) => SyncError::RemoteAbort(reason),
        _ => SyncError::UnexpectedMessage,
    }
}

const fn selection_mode(selection: Option<&SyncSelection>) -> SelectionMode {
    match selection {
        None | Some(SyncSelection::All) => SelectionMode::All,
        Some(SyncSelection::Selected { tables, rows }) if tables.is_empty() && rows.is_empty() => {
            SelectionMode::Empty
        }
        Some(SyncSelection::Selected { .. }) => SelectionMode::Chunks,
    }
}

fn catalog_digest_from_map(tables: &BTreeMap<String, Vec<RowSyncSummary>>) -> StateDigest {
    let mut all = Vec::new();
    for table in CATALOG_TABLES {
        if let Some(entries) = tables.get(table) {
            for entry in entries {
                all.push((table, entry.row, entry.digest));
            }
        }
    }
    let mut hasher = Sha256::new();
    hasher.update(b"ofdb-sql-catalog-digest-v10");
    hasher.update((all.len() as u64).to_le_bytes());
    for (table, row, digest) in all {
        hasher.update((table.len() as u64).to_le_bytes());
        hasher.update(table.as_bytes());
        hasher.update(row.as_bytes());
        hasher.update(digest.0);
    }
    DocumentDigest(hasher.finalize().into())
}

async fn read_catalog_digest<R, T>(codec: &R, tx: &T) -> Result<StateDigest, EngineError>
where
    R: SyncRowCodec,
    T: ReadTransaction,
{
    let mut map = BTreeMap::new();
    for table in CATALOG_TABLES {
        let summaries = codec.row_sync_summaries(tx, table, None, None).await?;
        map.insert(String::from(table), summaries);
    }
    Ok(catalog_digest_from_map(&map))
}

async fn exchange_hello<T>(
    transport: &mut T,
    role: SyncRole,
    local: &SyncHello,
    budget: &mut ReceiveBudget,
) -> Result<SyncHello, SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let max_frame = local.max_frame_bytes as usize;
    let message = SyncMessage::Hello(local.clone());
    let (remote, ws) = match role {
        SyncRole::Initiator => {
            send_message(transport, max_frame, &message).await?;
            budget.receive(transport).await?
        }
        SyncRole::Responder => {
            let remote = budget.receive(transport).await?;
            send_message(transport, max_frame, &message).await?;
            remote
        }
    };
    budget.refund_working_set(ws);
    let SyncMessage::Hello(hello) = remote else {
        return Err(unexpected_or_abort(remote));
    };
    if hello.protocol_version != PROTOCOL_VERSION {
        send_abort(
            transport,
            max_frame,
            format!("incompatible protocol version: {}", hello.protocol_version),
        )
        .await;
        return Err(SyncError::IncompatibleProtocol(hello.protocol_version));
    }
    if hello.max_frame_bytes < u32::try_from(MIN_FRAME_BYTES).unwrap_or(256)
        || hello.max_frame_bytes > u32::try_from(MAX_MESSAGE_BYTES).unwrap_or(u32::MAX)
    {
        return Err(SyncError::InvalidConfiguration);
    }
    Ok(hello)
}

async fn send_selection_chunks<E>(
    sender: &mut dyn SyncSender<E>,
    selection: &SyncSelection,
    max_units: usize,
    max_frame: usize,
) -> Result<usize, SyncError<E>>
where
    E: Display + MaybeSend,
{
    let SyncSelection::Selected { tables, rows } = selection else {
        return Ok(0);
    };
    let mut grouped: BTreeMap<String, Vec<Uuid>> = BTreeMap::new();
    for SyncKey::Row { table, row } in rows {
        grouped.entry(table.clone()).or_default().push(*row);
    }
    let mut sent = 0usize;
    let mut cur_tables: Vec<String> = Vec::new();
    let mut cur_rows: Vec<(String, Vec<Uuid>)> = Vec::new();
    let mut cur_count = 0usize;

    let flush = async |sender: &mut dyn SyncSender<E>,
                       tables: Vec<String>,
                       rows: Vec<(String, Vec<Uuid>)>,
                       is_final: bool| {
        let msg = SyncMessage::SelectionChunk(SelectionChunk {
            tables,
            rows,
            is_final,
        });
        send_message_on(sender, max_frame, &msg).await
    };

    for table in tables {
        if cur_count >= max_units && (!cur_tables.is_empty() || !cur_rows.is_empty()) {
            sent += flush(sender, take(&mut cur_tables), take(&mut cur_rows), false).await?;
            cur_count = 0;
        }
        cur_tables.push(table.clone());
        cur_count += 1;
    }
    for (table, ids) in grouped {
        for chunk in ids.chunks(max_units.max(1)) {
            if cur_count + chunk.len() > max_units
                && (!cur_tables.is_empty() || !cur_rows.is_empty())
            {
                sent += flush(sender, take(&mut cur_tables), take(&mut cur_rows), false).await?;
                cur_count = 0;
            }
            cur_rows.push((table.clone(), chunk.to_vec()));
            cur_count += chunk.len();
        }
    }
    sent += flush(sender, cur_tables, cur_rows, true).await?;
    Ok(sent)
}

async fn receive_selection_chunks<T>(
    transport: &mut T,
    max_frame: usize,
    budget: &mut ReceiveBudget,
) -> Result<SyncSelection, SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let mut tables = Vec::new();
    let mut rows = Vec::new();
    loop {
        let (message, ws) = budget.receive(transport).await?;
        budget.refund_working_set(ws);
        match message {
            SyncMessage::SelectionChunk(chunk) => {
                tables.extend(chunk.tables);
                for (table, ids) in chunk.rows {
                    for row in ids {
                        if let Err(err) = validate_row_id(&table, &row) {
                            send_abort(transport, max_frame, err.to_string()).await;
                            return Err(err.into());
                        }
                        rows.push(SyncKey::Row {
                            table: table.clone(),
                            row,
                        });
                    }
                }
                if chunk.is_final {
                    return Ok(SyncSelection::Selected { tables, rows });
                }
            }
            other => return Err(unexpected_or_abort(other)),
        }
    }
}

async fn exchange_selection<T>(
    transport: &mut T,
    role: SyncRole,
    local: Option<SyncSelection>,
    local_mode: SelectionMode,
    remote_mode: SelectionMode,
    max_units: usize,
    max_frame: usize,
    budget: &mut ReceiveBudget,
) -> Result<(SyncSelection, bool), SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    if local_mode == SelectionMode::All || remote_mode == SelectionMode::All {
        return Ok((SyncSelection::All, false));
    }
    if local_mode == SelectionMode::Empty && remote_mode == SelectionMode::Empty {
        return Ok((
            SyncSelection::Selected {
                tables: Vec::new(),
                rows: Vec::new(),
            },
            true,
        ));
    }
    let local_sel = local.unwrap_or(SyncSelection::Selected {
        tables: Vec::new(),
        rows: Vec::new(),
    });
    let remote_sel = match role {
        SyncRole::Initiator => {
            if local_mode == SelectionMode::Chunks {
                send_selection_chunks(
                    &mut DirectSender(transport),
                    &local_sel,
                    max_units,
                    max_frame,
                )
                .await?;
            }
            if remote_mode == SelectionMode::Chunks {
                receive_selection_chunks(transport, max_frame, budget).await?
            } else {
                SyncSelection::Selected {
                    tables: Vec::new(),
                    rows: Vec::new(),
                }
            }
        }
        SyncRole::Responder => {
            let remote = if remote_mode == SelectionMode::Chunks {
                receive_selection_chunks(transport, max_frame, budget).await?
            } else {
                SyncSelection::Selected {
                    tables: Vec::new(),
                    rows: Vec::new(),
                }
            };
            if local_mode == SelectionMode::Chunks {
                send_selection_chunks(
                    &mut DirectSender(transport),
                    &local_sel,
                    max_units,
                    max_frame,
                )
                .await?;
            }
            remote
        }
    };
    let mut union = local_sel.union(remote_sel);
    if let SyncSelection::Selected { tables, rows } = &union {
        for key in rows {
            let SyncKey::Row { table, row } = key;
            validate_row_id(table, row)?;
        }
        if tables
            .iter()
            .any(|t| catalog_table_for_storage(t).is_some())
            || rows
                .iter()
                .any(|SyncKey::Row { table, .. }| catalog_table_for_storage(table).is_some())
        {
            union = SyncSelection::All;
        }
    }
    let is_empty = matches!(
        &union,
        SyncSelection::Selected { tables, rows } if tables.is_empty() && rows.is_empty()
    );
    Ok((union, is_empty))
}

struct DirectSender<'a, T>(&'a mut T);

impl<T> SyncSender<T::Error> for DirectSender<'_, T>
where
    T: SyncTransport + MaybeSend,
{
    fn send_frame(&mut self, frame: Vec<u8>) -> BoxFuture<'_, Result<(), T::Error>> {
        Box::pin(self.0.send(frame))
    }
}

struct Level0Page {
    entries: Vec<TableRangeDigest>,
    page_end: Option<SyncKey>,
    has_more: bool,
}

async fn receive_level0<T>(
    transport: &mut T,
    dict: &mut TableDictReader,
    max_units: usize,
    budget: &mut ReceiveBudget,
) -> Result<Level0Page, SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let mut entries = Vec::new();
    let mut last_key: Option<(u8, String, Uuid)> = None;
    loop {
        let (msg, ws) = budget.receive(transport).await?;
        check_item_count(transport, budget.max_frame_bytes(), &msg, max_units).await?;
        budget.refund_working_set(ws);
        match msg {
            SyncMessage::TableDictionary(defs) => {
                dict.insert_entries(defs).map_err(SyncError::Protocol)?;
            }
            SyncMessage::TableRangeDigests {
                level: 0,
                entries: batch,
            } => {
                for item in &batch {
                    let table = dict.resolve(item.table_id).map_err(SyncError::Protocol)?;
                    let key = (catalog_order(table), String::from(table), item.start);
                    if last_key.as_ref().is_some_and(|prev| prev >= &key) {
                        send_abort(
                            transport,
                            budget.max_frame_bytes(),
                            String::from("manifest keys must increase"),
                        )
                        .await;
                        return Err(SyncError::Protocol(String::from(
                            "manifest keys must increase",
                        )));
                    }
                    last_key = Some(key);
                }
                entries.extend(batch);
            }
            SyncMessage::RangeDigestsEnd { page_end, has_more } => {
                return Ok(Level0Page {
                    entries,
                    page_end,
                    has_more,
                });
            }
            other => return Err(unexpected_or_abort(other)),
        }
    }
}

async fn receive_level1<T>(
    transport: &mut T,
    dict: &mut TableDictReader,
    max_units: usize,
    budget: &mut ReceiveBudget,
) -> Result<Vec<TableRangeDigest>, SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let mut entries = Vec::new();
    let mut last_by_table: BTreeMap<String, Uuid> = BTreeMap::new();
    loop {
        let (msg, ws) = budget.receive(transport).await?;
        check_item_count(transport, budget.max_frame_bytes(), &msg, max_units).await?;
        budget.refund_working_set(ws);
        match msg {
            SyncMessage::TableDictionary(defs) => {
                dict.insert_entries(defs).map_err(SyncError::Protocol)?;
            }
            SyncMessage::TableRangeDigests {
                level: 1,
                entries: batch,
            } => {
                for item in &batch {
                    let table = dict.resolve(item.table_id).map_err(SyncError::Protocol)?;
                    if let Some(prev) = last_by_table.get(table)
                        && *prev >= item.start
                    {
                        send_abort(
                            transport,
                            budget.max_frame_bytes(),
                            String::from("manifest keys must increase"),
                        )
                        .await;
                        return Err(SyncError::Protocol(String::from(
                            "manifest keys must increase",
                        )));
                    }
                    last_by_table.insert(String::from(table), item.start);
                }
                entries.extend(batch);
            }
            SyncMessage::PhaseEnd => return Ok(entries),
            other => return Err(unexpected_or_abort(other)),
        }
    }
}

async fn receive_row_summaries<T>(
    transport: &mut T,
    dict: &mut TableDictReader,
    max_units: usize,
    scope: Option<&TableScope<'_>>,
    budget: &mut ReceiveBudget,
) -> Result<BTreeMap<SyncKey, WireRowSummary>, SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let mut map = BTreeMap::new();
    let mut last_key: Option<SyncKey> = None;
    loop {
        let (msg, ws) = budget.receive(transport).await?;
        check_item_count(transport, budget.max_frame_bytes(), &msg, max_units).await?;
        budget.refund_working_set(ws);
        match msg {
            SyncMessage::TableDictionary(defs) => {
                dict.insert_entries(defs).map_err(SyncError::Protocol)?;
            }
            SyncMessage::RowSummaries(batch) => {
                for item in batch {
                    let table = dict.resolve(item.table_id).map_err(SyncError::Protocol)?;
                    validate_history_row_address(table, &item.row)?;
                    if let Some(scope) = scope
                        && !scope.permits_address(table)
                    {
                        return Err(SyncError::Engine(EngineError::InvalidQuery(
                            "Summary outside table scope",
                        )));
                    }
                    let key = SyncKey::Row {
                        table: String::from(table),
                        row: item.row,
                    };
                    if last_key
                        .as_ref()
                        .is_some_and(|prev| canonical_key_cmp(prev, &key).is_ge())
                    {
                        send_abort(
                            transport,
                            budget.max_frame_bytes(),
                            String::from("manifest keys must increase"),
                        )
                        .await;
                        return Err(SyncError::Protocol(String::from(
                            "manifest keys must increase",
                        )));
                    }
                    last_key = Some(key.clone());
                    map.insert(key, item);
                }
            }
            SyncMessage::PhaseEnd => return Ok(map),
            other => return Err(unexpected_or_abort(other)),
        }
    }
}

async fn receive_head_ancestors<T>(
    transport: &mut T,
    dict: &mut TableDictReader,
    max_units: usize,
    budget: &mut ReceiveBudget,
) -> Result<BTreeMap<SyncKey, Vec<[u8; 32]>>, SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let mut map = BTreeMap::new();
    loop {
        let (msg, ws) = budget.receive(transport).await?;
        check_item_count(transport, budget.max_frame_bytes(), &msg, max_units).await?;
        budget.refund_working_set(ws);
        match msg {
            SyncMessage::TableDictionary(defs) => {
                dict.insert_entries(defs).map_err(SyncError::Protocol)?;
            }
            SyncMessage::HeadAncestors(batch) => {
                for item in batch {
                    if item.ancestors.len() > MAX_ANCESTOR_HASHES {
                        return Err(SyncError::Protocol(String::from(
                            "too many ancestor hashes",
                        )));
                    }
                    let table = dict.resolve(item.table_id).map_err(SyncError::Protocol)?;
                    map.insert(
                        SyncKey::Row {
                            table: String::from(table),
                            row: item.row,
                        },
                        item.ancestors,
                    );
                }
            }
            SyncMessage::PhaseEnd => return Ok(map),
            other => return Err(unexpected_or_abort(other)),
        }
    }
}

async fn receive_snapshot_requests<T>(
    transport: &mut T,
    max_units: usize,
    budget: &mut ReceiveBudget,
) -> Result<Vec<(String, Uuid)>, SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let mut dict = TableDictReader::default();
    let mut out = Vec::new();
    loop {
        let (msg, ws) = budget.receive(transport).await?;
        budget.refund_working_set(ws);
        match msg {
            SyncMessage::RequestSnapshots {
                tables,
                requests,
                is_final,
            } => {
                if requests.len() > max_units {
                    let err = SyncError::MessageTooManyItems {
                        count: requests.len(),
                        max: max_units,
                    };
                    send_abort(transport, budget.max_frame_bytes(), err.to_string()).await;
                    return Err(err);
                }
                dict.insert_entries(tables).map_err(SyncError::Protocol)?;
                for req in requests {
                    let table = dict.resolve(req.table_id).map_err(SyncError::Protocol)?;
                    validate_history_row_address(table, &req.row)?;
                    out.push((String::from(table), req.row));
                }
                if is_final {
                    return Ok(out);
                }
            }
            other => return Err(unexpected_or_abort(other)),
        }
    }
}

async fn send_snapshot_requests<T>(
    transport: &mut T,
    requests: &[(String, Uuid)],
    max_units: usize,
    max_frame: usize,
) -> Result<usize, SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    if requests.is_empty() {
        return send_message(
            transport,
            max_frame,
            &SyncMessage::RequestSnapshots {
                tables: Vec::new(),
                requests: Vec::new(),
                is_final: true,
            },
        )
        .await;
    }
    let mut sent = 0usize;
    let mut dict = TableDictWriter::default();
    let mut chunk_reqs = Vec::new();
    for (index, (table, row)) in requests.iter().enumerate() {
        let table_id = dict.intern(table).map_err(SyncError::Protocol)?;
        chunk_reqs.push(SyncSnapshotRequest {
            table_id,
            row: *row,
        });
        let is_last = index + 1 == requests.len();
        if chunk_reqs.len() >= max_units || is_last {
            let msg = SyncMessage::RequestSnapshots {
                tables: dict.take_pending(),
                requests: take(&mut chunk_reqs),
                is_final: is_last,
            };
            sent += send_message(transport, max_frame, &msg).await?;
        }
    }
    Ok(sent)
}

async fn receive_done_or_phase<T>(
    transport: &mut T,
    budget: &mut ReceiveBudget,
) -> Result<SyncMessage, SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let (msg, ws) = budget.receive(transport).await?;
    budget.refund_working_set(ws);
    match msg {
        SyncMessage::Abort(reason) => Err(SyncError::RemoteAbort(reason)),
        other => Ok(other),
    }
}

async fn check_item_count<T>(
    transport: &mut T,
    max_frame: usize,
    message: &SyncMessage,
    max: usize,
) -> Result<(), SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let count = match message {
        SyncMessage::TableDictionary(items) => items.len(),
        SyncMessage::TableRangeDigests { entries, .. } => entries.len(),
        SyncMessage::RowSummaries(items) => items.len(),
        SyncMessage::HeadAncestors(items) => items.len(),
        SyncMessage::StateChunks(items) => items.len(),
        SyncMessage::DeltaChunks(items) => items.len(),
        SyncMessage::TombstoneBatch(items) => items.len(),
        SyncMessage::RequestSnapshots { requests, .. } => requests.len(),
        _ => 0,
    };
    if count > max {
        let error = SyncError::MessageTooManyItems { count, max };
        send_abort(transport, max_frame, error.to_string()).await;
        return Err(error);
    }
    Ok(())
}

const fn check_item_count_raw<E>(message: &SyncMessage, max: usize) -> Result<(), SyncError<E>> {
    let count = match message {
        SyncMessage::TableDictionary(items) => items.len(),
        SyncMessage::TableRangeDigests { entries, .. } => entries.len(),
        SyncMessage::RowSummaries(items) => items.len(),
        SyncMessage::HeadAncestors(items) => items.len(),
        SyncMessage::StateChunks(items) => items.len(),
        SyncMessage::DeltaChunks(items) => items.len(),
        SyncMessage::TombstoneBatch(items) => items.len(),
        SyncMessage::RequestSnapshots { requests, .. } => requests.len(),
        _ => 0,
    };
    if count > max {
        return Err(SyncError::MessageTooManyItems { count, max });
    }
    Ok(())
}

fn min_opt_key(left: Option<&SyncKey>, right: Option<&SyncKey>) -> Option<SyncKey> {
    match (left, right) {
        (Some(l), Some(r)) => {
            if canonical_key_cmp(l, r).is_le() {
                Some(l.clone())
            } else {
                Some(r.clone())
            }
        }
        (Some(l), None) => Some(l.clone()),
        (None, Some(r)) => Some(r.clone()),
        (None, None) => None,
    }
}

struct PageDiscovery {
    tables: BTreeMap<String, Vec<RowSyncSummary>>,
    page_end: Option<SyncKey>,
    has_more: bool,
    narrow_exact: bool,
}

#[allow(
    clippy::too_many_lines,
    reason = "single pinned read transaction collects catalog and bounded user page"
)]
async fn discover_page_in_tx<R, T>(
    codec: &R,
    tx: &T,
    selection: &SyncSelection,
    scope: Option<&TableScope<'_>>,
    cursor: Option<&SyncKey>,
    max_page_rows: usize,
    max_page_bytes: usize,
) -> Result<PageDiscovery, EngineError>
where
    R: SyncRowCodec,
    T: ReadTransaction,
{
    let mut tables_map: BTreeMap<String, Vec<RowSyncSummary>> = BTreeMap::new();
    if let SyncSelection::Selected { tables, rows } = selection
        && tables.is_empty()
        && cursor.is_none()
        && rows.len() <= max_page_rows
    {
        let mut bytes = 0u64;
        for key in rows {
            let SyncKey::Row { table, row } = key;
            if scope.is_some_and(|s| !s.permits_address(table)) {
                continue;
            }
            if let Some(summary) = codec.row_sync_summary(tx, table, *row).await? {
                bytes = bytes.saturating_add(summary.retained_bytes);
                tables_map.entry(table.clone()).or_default().push(summary);
            }
        }
        // Rows that exceed one page stream in pages like any other selection.
        if bytes <= max_page_bytes as u64 {
            for list in tables_map.values_mut() {
                list.sort_by_key(|s| s.row);
            }
            return Ok(PageDiscovery {
                tables: tables_map,
                page_end: None,
                has_more: false,
                narrow_exact: true,
            });
        }
        tables_map.clear();
    }

    for table in CATALOG_TABLES {
        let mut summaries = codec.row_sync_summaries(tx, table, None, None).await?;
        if let Some(scope) = scope {
            summaries.retain(|s| {
                scope.permits(&SyncKey::Row {
                    table: String::from(table),
                    row: s.row,
                })
            });
        }
        if !summaries.is_empty() {
            tables_map.insert(String::from(table), summaries);
        }
    }

    let mut user_tables = match selection {
        SyncSelection::All => {
            if let Some(scope) = scope {
                scope.names.clone()
            } else {
                active_table_names(tx, codec).await?
            }
        }
        SyncSelection::Selected { tables, rows } => {
            let mut set: BTreeSet<String> = tables.iter().cloned().collect();
            for SyncKey::Row { table, .. } in rows {
                if catalog_order(table) == 4 {
                    set.insert(table.clone());
                }
            }
            set.into_iter().collect()
        }
    };
    user_tables.retain(|t| catalog_order(t) == 4 && scope.is_none_or(|s| s.permits_address(t)));
    user_tables.sort_unstable();
    user_tables.dedup();

    let selected_rows_filter: Option<BTreeMap<String, BTreeSet<Uuid>>> = match selection {
        SyncSelection::All => None,
        SyncSelection::Selected { tables, rows } => {
            let mut map: BTreeMap<String, BTreeSet<Uuid>> = BTreeMap::new();
            for SyncKey::Row { table, row } in rows {
                if !tables.contains(table) {
                    map.entry(table.clone()).or_default().insert(*row);
                }
            }
            Some(map)
        }
    };

    let mut user_rows_collected = 0usize;
    let mut user_bytes_collected = 0usize;
    let mut page_end: Option<SyncKey> = None;
    let mut has_more = false;

    for table in user_tables {
        let (after_row, should_skip_table) = match cursor {
            Some(SyncKey::Row { table: ct, row: cr }) if catalog_order(ct) == 4 => {
                match table.as_str().cmp(ct.as_str()) {
                    Ordering::Less => (None, true),
                    Ordering::Equal => (Some(*cr), false),
                    Ordering::Greater => (None, false),
                }
            }
            _ => (None, false),
        };
        if should_skip_table {
            continue;
        }

        let remaining_rows = max_page_rows.saturating_sub(user_rows_collected);
        if user_rows_collected > 0 && remaining_rows == 0 {
            let peek = codec
                .row_sync_summaries(tx, &table, after_row, Some(1))
                .await?;
            if !peek.is_empty() {
                has_more = true;
                break;
            }
            continue;
        }

        let fetch_limit = if selected_rows_filter
            .as_ref()
            .is_some_and(|m| m.contains_key(&table))
        {
            None
        } else {
            Some(remaining_rows.saturating_add(1).max(2))
        };
        let mut summaries = codec
            .row_sync_summaries(tx, &table, after_row, fetch_limit)
            .await?;
        if let Some(filter) = selected_rows_filter.as_ref().and_then(|m| m.get(&table)) {
            summaries.retain(|s| filter.contains(&s.row));
        }

        let mut admitted = Vec::new();
        for summary in summaries {
            let row_weight = usize::try_from(summary.retained_bytes)
                .unwrap_or(usize::MAX)
                .max(64);
            if user_rows_collected > 0
                && (user_rows_collected >= max_page_rows
                    || user_bytes_collected.saturating_add(row_weight) > max_page_bytes)
            {
                has_more = true;
                break;
            }
            page_end = Some(SyncKey::Row {
                table: table.clone(),
                row: summary.row,
            });
            user_rows_collected += 1;
            user_bytes_collected = user_bytes_collected.saturating_add(row_weight);
            admitted.push(summary);
        }
        if !admitted.is_empty() {
            tables_map.insert(table, admitted);
        }
        if has_more {
            break;
        }
    }

    Ok(PageDiscovery {
        tables: tables_map,
        page_end: if has_more { page_end } else { None },
        has_more,
        narrow_exact: false,
    })
}

enum PlannedItem {
    Tombstone {
        table: String,
        row: Uuid,
        digest: StateDigest,
        metadata: Vec<u8>,
    },
    Snapshot {
        table: String,
        row: Uuid,
        digest: StateDigest,
        state: Vec<u8>,
        metadata: Vec<u8>,
    },
    Delta {
        table: String,
        row: Uuid,
        id: SyncChangeId,
        payload: Vec<u8>,
    },
}

#[derive(Default)]
struct SendCounts {
    snapshots: usize,
    tombstones: usize,
    changes: usize,
    wire_bytes: usize,
}

#[derive(Default)]
struct RecvCounts {
    catalog_snapshots: usize,
    catalog_changes: usize,
    data_snapshots: usize,
    data_changes: usize,
    tombstones: usize,
    working_set_charged: usize,
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "session engine coordinates handshake, discovery, streaming, apply, recovery, and paging"
)]
async fn synchronize_scoped<K, R, T, F, Q, U>(
    engine: &Engine<K, R>,
    pinned_tx: Option<&K::ReadTransaction>,
    transport: &mut T,
    config: &SessionConfig,
    role: SyncRole,
    stage_factory: &F,
    mut check: Q,
    mut scope: Option<TableScope<'_>>,
    selection: Option<SyncSelection>,
    mut cursor: Option<&mut RangeCursor>,
    pull_only: bool,
    mut capture: Option<&mut RemoteDelta>,
    mut budget: ReceiveBudget,
) -> Result<SyncResult, SyncError<T::Error>>
where
    Q: FnMut() -> U + MaybeSend,
    U: Future<Output = Result<(), String>> + MaybeSend,
    K: Kernel,
    R: SyncRowCodec,
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
    F: SyncStageFactory,
    F::Stage: 'static,
{
    if !config.validate() {
        return Err(SyncError::InvalidConfiguration);
    }

    let authority = scope.clone();
    let mut check = || {
        let pending = sync_stage(&mut check);
        let authority = authority.as_ref();
        sync_stage(|| async move {
            pending.await?;
            if let Some(scope) = authority {
                sync_stage(|| scope.unchanged(engine))
                    .await
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        }) as CheckFuture<'_>
    };

    let receiving_only = pull_only && role == SyncRole::Initiator && capture.is_none();
    let local_mode = selection_mode(selection.as_ref());
    // The zero digest says that this side applies no page, so no catalog change restarts it.
    let local_catalog_digest =
        if local_mode == SelectionMode::Empty || receiving_only || capture.is_some() {
            DocumentDigest([0u8; 32])
        } else if let Some(tx) = pinned_tx {
            match read_catalog_digest(engine.reconciler(), tx).await {
                Ok(d) => d,
                Err(err) => {
                    send_abort(transport, config.max_frame_bytes, err.to_string()).await;
                    return Err(err.into());
                }
            }
        } else {
            match engine
                .read_transaction(|codec, tx| Box::pin(read_catalog_digest(codec, tx)))
                .await
            {
                Ok(d) => d,
                Err(err) => {
                    send_abort(transport, config.max_frame_bytes, err.to_string()).await;
                    return Err(err.into());
                }
            }
        };

    let resumable = cursor.is_some();
    let initial_cursor_key = cursor.as_ref().and_then(|c| c.next_after.clone());
    let local_hello = SyncHello {
        protocol_version: PROTOCOL_VERSION,
        max_frame_bytes: u32::try_from(config.max_frame_bytes.min(MAX_MESSAGE_BYTES))
            .unwrap_or(u32::MAX),
        selection_mode: local_mode,
        resumable,
        cursor: initial_cursor_key.clone(),
        catalog_digest: local_catalog_digest,
    };
    let remote_hello = exchange_hello(transport, role, &local_hello, &mut budget).await?;
    let max_frame = config
        .max_frame_bytes
        .min(MAX_MESSAGE_BYTES)
        .min(remote_hello.max_frame_bytes as usize);
    budget.set_max_frame_bytes(max_frame);
    let session_resumable = resumable && remote_hello.resumable;
    // Applied pages depend on the catalog, so a different one restarts the range. A capture
    // applies nothing until it completes, and its caller rejects a changed source.
    let unapplied = DocumentDigest([0u8; 32]);
    let restart = local_catalog_digest != unapplied
        && remote_hello.catalog_digest != unapplied
        && local_catalog_digest != remote_hello.catalog_digest;
    let mut current_cursor = if !session_resumable || restart {
        None
    } else {
        min_opt_key(initial_cursor_key.as_ref(), remote_hello.cursor.as_ref())
    };
    if let Some(c) = cursor.as_deref_mut()
        && restart
    {
        c.reset();
    }

    let (active_selection, is_empty_selection) = exchange_selection(
        transport,
        role,
        selection,
        local_mode,
        remote_hello.selection_mode,
        config.max_units_per_frame,
        max_frame,
        &mut budget,
    )
    .await?;

    if is_empty_selection {
        match role {
            SyncRole::Initiator => {
                send_message(transport, max_frame, &SyncMessage::Done).await?;
                let msg = receive_done_or_phase(transport, &mut budget).await?;
                if msg != SyncMessage::Done {
                    return Err(SyncError::UnexpectedMessage);
                }
            }
            SyncRole::Responder => {
                let msg = receive_done_or_phase(transport, &mut budget).await?;
                if msg != SyncMessage::Done {
                    return Err(SyncError::UnexpectedMessage);
                }
                send_message(transport, max_frame, &SyncMessage::Done).await?;
            }
        }
        if let Some(c) = cursor.as_deref_mut() {
            c.next_after = None;
            c.complete = true;
        }
        return Ok(SyncResult::default());
    }

    let mut total = SyncResult {
        completed: false,
        ..SyncResult::default()
    };
    let mut sent_wire_total = 0usize;

    loop {
        let owned_tx = if pinned_tx.is_none() {
            Some(engine.kernel().read_transaction().await?)
        } else {
            None
        };
        let tx = pinned_tx
            .or(owned_tx.as_ref())
            .expect("pinned or owned read transaction");
        let codec = engine.reconciler();

        let mut discovery = if receiving_only {
            PageDiscovery {
                tables: BTreeMap::new(),
                page_end: None,
                has_more: false,
                narrow_exact: false,
            }
        } else {
            match discover_page_in_tx(
                codec,
                tx,
                &active_selection,
                scope.as_ref(),
                current_cursor.as_ref(),
                config.max_page_rows,
                config.max_page_bytes,
            )
            .await
            {
                Ok(d) => d,
                Err(err) => {
                    drop(owned_tx);
                    send_abort(transport, max_frame, err.to_string()).await;
                    return Err(err.into());
                }
            }
        };

        let mut local_dict = TableDictWriter::default();
        let mut remote_dict = TableDictReader::default();
        let mut level0_local = Vec::new();
        if !discovery.narrow_exact {
            let mut ordered_tables: Vec<&String> = discovery.tables.keys().collect();
            ordered_tables.sort_by(|a, b| {
                catalog_order(a)
                    .cmp(&catalog_order(b))
                    .then_with(|| a.cmp(b))
            });
            for table in ordered_tables {
                let rows = &discovery.tables[table];
                if rows.is_empty() {
                    continue;
                }
                let table_id = local_dict.intern(table).map_err(SyncError::Protocol)?;
                let digest = TableRangeDigest {
                    table_id,
                    start: rows[0].row,
                    end: rows[rows.len() - 1].row,
                    count: u32::try_from(rows.len()).unwrap_or(u32::MAX),
                    digest: range_digest(rows),
                };
                level0_local.push(digest);
            }
        }

        let remote_level0 = if discovery.narrow_exact {
            Level0Page {
                entries: Vec::new(),
                page_end: None,
                has_more: false,
            }
        } else {
            let local_dict_entries = local_dict.take_pending();
            let local_page_end = discovery.page_end.clone();
            let local_has_more = discovery.has_more;
            match role {
                SyncRole::Initiator => {
                    if !local_dict_entries.is_empty() {
                        for frame in batch_frames(
                            &local_dict_entries,
                            config.max_units_per_frame,
                            max_frame,
                            SyncMessage::TableDictionary,
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    if !level0_local.is_empty() {
                        for frame in batch_frames(
                            &level0_local,
                            config.max_units_per_frame,
                            max_frame,
                            |entries| SyncMessage::TableRangeDigests { level: 0, entries },
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    sent_wire_total = sent_wire_total.saturating_add(
                        send_message(
                            transport,
                            max_frame,
                            &SyncMessage::RangeDigestsEnd {
                                page_end: local_page_end,
                                has_more: local_has_more,
                            },
                        )
                        .await?,
                    );
                    receive_level0(
                        transport,
                        &mut remote_dict,
                        config.max_units_per_frame,
                        &mut budget,
                    )
                    .await?
                }
                SyncRole::Responder => {
                    let remote = receive_level0(
                        transport,
                        &mut remote_dict,
                        config.max_units_per_frame,
                        &mut budget,
                    )
                    .await?;
                    if !local_dict_entries.is_empty() {
                        for frame in batch_frames(
                            &local_dict_entries,
                            config.max_units_per_frame,
                            max_frame,
                            SyncMessage::TableDictionary,
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    if !level0_local.is_empty() {
                        for frame in batch_frames(
                            &level0_local,
                            config.max_units_per_frame,
                            max_frame,
                            |entries| SyncMessage::TableRangeDigests { level: 0, entries },
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    sent_wire_total = sent_wire_total.saturating_add(
                        send_message(
                            transport,
                            max_frame,
                            &SyncMessage::RangeDigestsEnd {
                                page_end: local_page_end,
                                has_more: local_has_more,
                            },
                        )
                        .await?,
                    );
                    remote
                }
            }
        };

        let page_has_more = discovery.has_more || remote_level0.has_more;
        let common_end = min_opt_key(discovery.page_end.as_ref(), remote_level0.page_end.as_ref());
        let local_differs_from_common = discovery.page_end.as_ref() != common_end.as_ref();
        let remote_differs_from_common = remote_level0.page_end.as_ref() != common_end.as_ref();
        let mut clipped_tables: BTreeSet<String> = BTreeSet::new();
        if let Some(SyncKey::Row {
            table: end_table,
            row: end_row,
        }) = &common_end
        {
            discovery.tables.retain(|table, rows| {
                if catalog_order(table) < 4 {
                    return true;
                }
                if table.as_str() > end_table.as_str() {
                    clipped_tables.insert(table.clone());
                    return false;
                }
                if table.as_str() == end_table.as_str() {
                    let before = rows.len();
                    rows.retain(|s| s.row <= *end_row);
                    if rows.len() != before
                        || local_differs_from_common
                        || remote_differs_from_common
                    {
                        clipped_tables.insert(table.clone());
                    }
                }
                !rows.is_empty()
            });
        }

        let mut remote_l0_by_name: BTreeMap<String, TableRangeDigest> = BTreeMap::new();
        for entry in remote_level0.entries {
            let name = String::from(
                remote_dict
                    .resolve(entry.table_id)
                    .map_err(SyncError::Protocol)?,
            );
            if catalog_order(&name) == 4
                && let Some(SyncKey::Row {
                    table: end_table, ..
                }) = &common_end
                && name.as_str() > end_table.as_str()
            {
                clipped_tables.insert(name);
                continue;
            }
            remote_l0_by_name.insert(name, entry);
        }

        let mut matched_tables: BTreeSet<String> = BTreeSet::new();
        let mut local_only_tables: BTreeSet<String> = BTreeSet::new();
        let mut bucket_tables: BTreeSet<String> = BTreeSet::new();
        let mut summary_tables: BTreeSet<String> = BTreeSet::new();

        if discovery.narrow_exact {
            for table in discovery.tables.keys() {
                summary_tables.insert(table.clone());
            }
        } else {
            let all_names: BTreeSet<String> = discovery
                .tables
                .keys()
                .chain(remote_l0_by_name.keys())
                .cloned()
                .collect();
            for name in all_names {
                let local_rows = discovery.tables.get(&name);
                let remote_entry = remote_l0_by_name.get(&name);
                match (local_rows, remote_entry) {
                    (Some(_), None) => {
                        local_only_tables.insert(name);
                    }
                    (None, Some(_) | None) => {}
                    (Some(rows), Some(remote)) => {
                        let clipped = clipped_tables.contains(&name)
                            || common_end.as_ref().is_some_and(
                                |SyncKey::Row {
                                     table: end_table, ..
                                 }| {
                                    name == *end_table
                                        && (local_differs_from_common || remote_differs_from_common)
                                },
                            );
                        let local_end_matches = rows.last().is_some_and(|r| r.row == remote.end);
                        let local_digest = range_digest(rows);
                        if !clipped
                            && rows.len() == remote.count as usize
                            && rows[0].row == remote.start
                            && local_end_matches
                            && local_digest == remote.digest
                        {
                            matched_tables.insert(name);
                        } else if !clipped
                            && rows.len().max(remote.count as usize) > SUB_BUCKET_THRESHOLD
                        {
                            bucket_tables.insert(name);
                        } else {
                            summary_tables.insert(name);
                        }
                    }
                }
            }
        }

        let mut local_buckets_by_table: BTreeMap<
            String,
            Vec<(TableRangeDigest, &[RowSyncSummary])>,
        > = BTreeMap::new();
        let mut send_l1 = Vec::new();
        let mut ordered_bucket_tables: Vec<String> = bucket_tables.iter().cloned().collect();
        ordered_bucket_tables.sort_by(|a, b| {
            catalog_order(a)
                .cmp(&catalog_order(b))
                .then_with(|| a.cmp(b))
        });
        for name in &ordered_bucket_tables {
            if let Some(rows) = discovery.tables.get(name) {
                let tid = local_dict.intern(name).map_err(SyncError::Protocol)?;
                let parts = partition_range_buckets(tid, rows);
                for (digest, _) in &parts {
                    send_l1.push(digest.clone());
                }
                local_buckets_by_table.insert(name.clone(), parts);
            }
        }
        let remote_l1 = if discovery.narrow_exact {
            Vec::new()
        } else {
            let extra_dict = local_dict.take_pending();
            match role {
                SyncRole::Initiator => {
                    if !extra_dict.is_empty() {
                        for frame in batch_frames(
                            &extra_dict,
                            config.max_units_per_frame,
                            max_frame,
                            SyncMessage::TableDictionary,
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    if !send_l1.is_empty() {
                        for frame in batch_frames(
                            &send_l1,
                            config.max_units_per_frame,
                            max_frame,
                            |entries| SyncMessage::TableRangeDigests { level: 1, entries },
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    sent_wire_total = sent_wire_total.saturating_add(
                        send_message(transport, max_frame, &SyncMessage::PhaseEnd).await?,
                    );
                    receive_level1(
                        transport,
                        &mut remote_dict,
                        config.max_units_per_frame,
                        &mut budget,
                    )
                    .await?
                }
                SyncRole::Responder => {
                    let remote = receive_level1(
                        transport,
                        &mut remote_dict,
                        config.max_units_per_frame,
                        &mut budget,
                    )
                    .await?;
                    if !extra_dict.is_empty() {
                        for frame in batch_frames(
                            &extra_dict,
                            config.max_units_per_frame,
                            max_frame,
                            SyncMessage::TableDictionary,
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    if !send_l1.is_empty() {
                        for frame in batch_frames(
                            &send_l1,
                            config.max_units_per_frame,
                            max_frame,
                            |entries| SyncMessage::TableRangeDigests { level: 1, entries },
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    sent_wire_total = sent_wire_total.saturating_add(
                        send_message(transport, max_frame, &SyncMessage::PhaseEnd).await?,
                    );
                    remote
                }
            }
        };

        let mut remote_l1_by_table: BTreeMap<String, BTreeSet<(Uuid, Uuid, u32, StateDigest)>> =
            BTreeMap::new();
        for entry in remote_l1 {
            let name = String::from(
                remote_dict
                    .resolve(entry.table_id)
                    .map_err(SyncError::Protocol)?,
            );
            remote_l1_by_table.entry(name).or_default().insert((
                entry.start,
                entry.end,
                entry.count,
                entry.digest,
            ));
        }

        let mut local_summaries_to_send: Vec<WireRowSummary> = Vec::new();
        let mut local_summary_map: BTreeMap<SyncKey, RowSyncSummary> = BTreeMap::new();
        let mut direct_send_keys: Vec<(String, RowSyncSummary)> = Vec::new();

        for name in &local_only_tables {
            if let Some(rows) = discovery.tables.get(name) {
                for row in rows {
                    direct_send_keys.push((name.clone(), row.clone()));
                }
            }
        }

        let mut ordered_summary_tables: Vec<String> = summary_tables.iter().cloned().collect();
        ordered_summary_tables.sort_by(|a, b| {
            catalog_order(a)
                .cmp(&catalog_order(b))
                .then_with(|| a.cmp(b))
        });
        for name in ordered_summary_tables {
            if let Some(rows) = discovery.tables.get(&name) {
                let tid = local_dict.intern(&name).map_err(SyncError::Protocol)?;
                for row in rows {
                    local_summaries_to_send.push(WireRowSummary {
                        table_id: tid,
                        row: row.row,
                        digest: row.digest,
                        heads: row.heads.clone(),
                        metadata_digest: row.metadata_digest,
                        deleted: row.deleted,
                    });
                    local_summary_map.insert(
                        SyncKey::Row {
                            table: name.clone(),
                            row: row.row,
                        },
                        row.clone(),
                    );
                }
            }
        }

        for (name, buckets) in &local_buckets_by_table {
            let remote_set = remote_l1_by_table.get(name);
            let tid = local_dict.intern(name).map_err(SyncError::Protocol)?;
            for (digest, rows) in buckets {
                let tuple = (digest.start, digest.end, digest.count, digest.digest);
                if remote_set.is_some_and(|set| set.contains(&tuple)) {
                    continue;
                }
                for row in *rows {
                    local_summaries_to_send.push(WireRowSummary {
                        table_id: tid,
                        row: row.row,
                        digest: row.digest,
                        heads: row.heads.clone(),
                        metadata_digest: row.metadata_digest,
                        deleted: row.deleted,
                    });
                    local_summary_map.insert(
                        SyncKey::Row {
                            table: name.clone(),
                            row: row.row,
                        },
                        row.clone(),
                    );
                }
            }
        }

        let _ = matched_tables;
        // The receiver requires one canonical order across whole and bucketed tables.
        local_summaries_to_send.sort_by_cached_key(|summary| {
            let table = local_dict.name(summary.table_id);
            (catalog_order(table), String::from(table), summary.row)
        });
        let dict_for_summaries = local_dict.take_pending();
        let remote_summaries = if discovery.narrow_exact
            && local_summaries_to_send.is_empty()
            && receiving_only
        {
            BTreeMap::new()
        } else {
            match role {
                SyncRole::Initiator => {
                    if !dict_for_summaries.is_empty() {
                        for frame in batch_frames(
                            &dict_for_summaries,
                            config.max_units_per_frame,
                            max_frame,
                            SyncMessage::TableDictionary,
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    if !local_summaries_to_send.is_empty() {
                        for frame in batch_frames(
                            &local_summaries_to_send,
                            config.max_units_per_frame,
                            max_frame,
                            SyncMessage::RowSummaries,
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    sent_wire_total = sent_wire_total.saturating_add(
                        send_message(transport, max_frame, &SyncMessage::PhaseEnd).await?,
                    );
                    receive_row_summaries(
                        transport,
                        &mut remote_dict,
                        config.max_units_per_frame,
                        scope.as_ref(),
                        &mut budget,
                    )
                    .await?
                }
                SyncRole::Responder => {
                    let remote = receive_row_summaries(
                        transport,
                        &mut remote_dict,
                        config.max_units_per_frame,
                        scope.as_ref(),
                        &mut budget,
                    )
                    .await?;
                    if !dict_for_summaries.is_empty() {
                        for frame in batch_frames(
                            &dict_for_summaries,
                            config.max_units_per_frame,
                            max_frame,
                            SyncMessage::TableDictionary,
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    if !local_summaries_to_send.is_empty() {
                        for frame in batch_frames(
                            &local_summaries_to_send,
                            config.max_units_per_frame,
                            max_frame,
                            SyncMessage::RowSummaries,
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    sent_wire_total = sent_wire_total.saturating_add(
                        send_message(transport, max_frame, &SyncMessage::PhaseEnd).await?,
                    );
                    remote
                }
            }
        };

        // A capturing initiator sends nothing. It records the rows that differ from the peer.
        if let Some(delta) = capture.as_deref_mut() {
            for (table, row) in take(&mut direct_send_keys) {
                delta.absent.insert(SyncKey::Row {
                    table,
                    row: row.row,
                });
            }
            for (key, local) in &local_summary_map {
                if remote_summaries
                    .get(key)
                    .is_none_or(|remote| remote.digest != local.digest)
                {
                    delta.absent.insert(key.clone());
                }
            }
            local_summary_map.clear();
        }

        // A pull serves whole rows, so the initiator holds each remote state exactly.
        let mut head_mismatch_rows: BTreeSet<SyncKey> = BTreeSet::new();
        for (key, local) in local_summary_map.iter().filter(|_| !pull_only) {
            if let Some(remote) = remote_summaries.get(key)
                && local.digest != remote.digest
                && !local.deleted
                && !remote.deleted
                && local.metadata_digest == remote.metadata_digest
                && !local.heads.is_empty()
                && !remote.heads.is_empty()
            {
                head_mismatch_rows.insert(key.clone());
            }
        }

        let mut planned_items: Vec<PlannedItem> = Vec::new();
        let mut diverged_rows: Vec<(SyncKey, String, Uuid)> = Vec::new();
        let mut fast_forward_rows: BTreeMap<SyncKey, Vec<[u8; 32]>> = BTreeMap::new();
        let mut snapshot_fallback_rows: Vec<(SyncKey, String, Uuid)> = Vec::new();

        let export_row_snapshot = |table: String, row: RowSyncSummary| async move {
            let metadata = codec.export_metadata(tx, &table, row.row).await?;
            if row.deleted {
                return Ok::<PlannedItem, EngineError>(PlannedItem::Tombstone {
                    table,
                    row: row.row,
                    digest: row.digest,
                    metadata,
                });
            }
            let state = codec
                .export_state(tx, &table, row.row, config.max_row_history_bytes)
                .await?
                .unwrap_or_default();
            if state.len().saturating_add(metadata.len()) > config.max_row_history_bytes {
                return Err(EngineError::LimitExceeded);
            }
            Ok(PlannedItem::Snapshot {
                table,
                row: row.row,
                digest: row.digest,
                state,
                metadata,
            })
        };

        for (table, row) in direct_send_keys {
            match export_row_snapshot(table, row).await {
                Ok(item) => planned_items.push(item),
                Err(err) => {
                    drop(owned_tx);
                    send_abort(transport, max_frame, err.to_string()).await;
                    return Err(err.into());
                }
            }
        }

        for (key, local) in &local_summary_map {
            let SyncKey::Row { table, row } = key;
            let remote = remote_summaries.get(key);
            if remote.is_some_and(|r| r.digest == local.digest) {
                continue;
            }
            let use_delta = remote.is_some_and(|r| {
                !pull_only
                    && !local.deleted
                    && !r.deleted
                    && local.metadata_digest == r.metadata_digest
                    && !local.heads.is_empty()
                    && !r.heads.is_empty()
            });
            if !use_delta {
                match export_row_snapshot(table.clone(), local.clone()).await {
                    Ok(item) => planned_items.push(item),
                    Err(err) => {
                        drop(owned_tx);
                        send_abort(transport, max_frame, err.to_string()).await;
                        return Err(err.into());
                    }
                }
                continue;
            }
            let remote = remote.expect("checked above");
            match codec
                .export_delta_after(tx, table, *row, &remote.heads, config.max_row_history_bytes)
                .await
            {
                Ok(ExportedDelta::Changes(changes)) => {
                    fast_forward_rows.insert(key.clone(), remote.heads.clone());
                    for (id, payload) in changes {
                        planned_items.push(PlannedItem::Delta {
                            table: table.clone(),
                            row: *row,
                            id,
                            payload,
                        });
                    }
                }
                Ok(ExportedDelta::Diverged) => {
                    diverged_rows.push((key.clone(), table.clone(), *row));
                }
                Ok(ExportedDelta::UseSnapshot) => {
                    snapshot_fallback_rows.push((key.clone(), table.clone(), *row));
                    match export_row_snapshot(table.clone(), local.clone()).await {
                        Ok(item) => planned_items.push(item),
                        Err(err) => {
                            drop(owned_tx);
                            send_abort(transport, max_frame, err.to_string()).await;
                            return Err(err.into());
                        }
                    }
                }
                Err(err) => {
                    drop(owned_tx);
                    send_abort(transport, max_frame, err.to_string()).await;
                    return Err(err.into());
                }
            }
        }

        if !head_mismatch_rows.is_empty() {
            let mut local_ancestors = Vec::new();
            for (SyncKey::Row { table, row }, remote_heads) in &fast_forward_rows {
                let tid = local_dict.intern(table).map_err(SyncError::Protocol)?;
                if !remote_heads.is_empty() {
                    local_ancestors.push(RowHeadAncestors {
                        table_id: tid,
                        row: *row,
                        ancestors: remote_heads.clone(),
                    });
                }
            }
            for (_key, table, row) in diverged_rows.iter().chain(snapshot_fallback_rows.iter()) {
                let tid = local_dict.intern(table).map_err(SyncError::Protocol)?;
                let ancestors = match codec
                    .head_ancestors(tx, table, *row, MAX_ANCESTOR_HASHES)
                    .await
                {
                    Ok(a) => a,
                    Err(err) => {
                        drop(owned_tx);
                        send_abort(transport, max_frame, err.to_string()).await;
                        return Err(err.into());
                    }
                };
                if !ancestors.is_empty() {
                    local_ancestors.push(RowHeadAncestors {
                        table_id: tid,
                        row: *row,
                        ancestors,
                    });
                }
            }
            let anc_dict = local_dict.take_pending();
            let remote_ancestors = match role {
                SyncRole::Initiator => {
                    if !anc_dict.is_empty() {
                        for frame in batch_frames(
                            &anc_dict,
                            config.max_units_per_frame,
                            max_frame,
                            SyncMessage::TableDictionary,
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    if !local_ancestors.is_empty() {
                        for frame in batch_frames(
                            &local_ancestors,
                            config.max_units_per_frame,
                            max_frame,
                            SyncMessage::HeadAncestors,
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    sent_wire_total = sent_wire_total.saturating_add(
                        send_message(transport, max_frame, &SyncMessage::PhaseEnd).await?,
                    );
                    receive_head_ancestors(
                        transport,
                        &mut remote_dict,
                        config.max_units_per_frame,
                        &mut budget,
                    )
                    .await?
                }
                SyncRole::Responder => {
                    let remote = receive_head_ancestors(
                        transport,
                        &mut remote_dict,
                        config.max_units_per_frame,
                        &mut budget,
                    )
                    .await?;
                    if !anc_dict.is_empty() {
                        for frame in batch_frames(
                            &anc_dict,
                            config.max_units_per_frame,
                            max_frame,
                            SyncMessage::TableDictionary,
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    if !local_ancestors.is_empty() {
                        for frame in batch_frames(
                            &local_ancestors,
                            config.max_units_per_frame,
                            max_frame,
                            SyncMessage::HeadAncestors,
                        )
                        .map_err(SyncError::Protocol)?
                        {
                            sent_wire_total = sent_wire_total
                                .saturating_add(send_message(transport, max_frame, &frame).await?);
                        }
                    }
                    sent_wire_total = sent_wire_total.saturating_add(
                        send_message(transport, max_frame, &SyncMessage::PhaseEnd).await?,
                    );
                    remote
                }
            };
            for (key, table, row) in diverged_rows {
                let maybe_anc = remote_ancestors.get(&key).filter(|a| !a.is_empty());
                if let Some(anc) = maybe_anc {
                    match codec
                        .export_delta_from_ancestors(
                            tx,
                            &table,
                            row,
                            anc,
                            config.max_row_history_bytes,
                        )
                        .await
                    {
                        Ok(ExportedDelta::Changes(changes)) => {
                            for (id, payload) in changes {
                                planned_items.push(PlannedItem::Delta {
                                    table: table.clone(),
                                    row,
                                    id,
                                    payload,
                                });
                            }
                        }
                        Ok(ExportedDelta::UseSnapshot | ExportedDelta::Diverged) => {
                            let summary = local_summary_map[&key].clone();
                            match export_row_snapshot(table, summary).await {
                                Ok(item) => planned_items.push(item),
                                Err(err) => {
                                    drop(owned_tx);
                                    send_abort(transport, max_frame, err.to_string()).await;
                                    return Err(err.into());
                                }
                            }
                        }
                        Err(err) => {
                            drop(owned_tx);
                            send_abort(transport, max_frame, err.to_string()).await;
                            return Err(err.into());
                        }
                    }
                } else {
                    let summary = local_summary_map[&key].clone();
                    match export_row_snapshot(table, summary).await {
                        Ok(item) => planned_items.push(item),
                        Err(err) => {
                            drop(owned_tx);
                            send_abort(transport, max_frame, err.to_string()).await;
                            return Err(err.into());
                        }
                    }
                }
            }
        }

        if let Some(scope_ref) = scope.as_ref() {
            let mut candidate_keys = Vec::new();
            for item in &planned_items {
                let (key, valid) = match item {
                    PlannedItem::Snapshot {
                        table,
                        row,
                        state,
                        metadata,
                        ..
                    } => {
                        let mut s = scope_ref.clone();
                        let res = s
                            .validate_payload(engine, table, *row, &[state], metadata)
                            .await;
                        (
                            SyncKey::Row {
                                table: table.clone(),
                                row: *row,
                            },
                            res,
                        )
                    }
                    PlannedItem::Tombstone {
                        table,
                        row,
                        metadata,
                        ..
                    } => {
                        let mut s = scope_ref.clone();
                        let res = s.validate_payload(engine, table, *row, &[], metadata).await;
                        (
                            SyncKey::Row {
                                table: table.clone(),
                                row: *row,
                            },
                            res,
                        )
                    }
                    PlannedItem::Delta {
                        table,
                        row,
                        payload,
                        ..
                    } => {
                        let mut s = scope_ref.clone();
                        let res = s
                            .validate_payload(engine, table, *row, &[payload], &[])
                            .await;
                        (
                            SyncKey::Row {
                                table: table.clone(),
                                row: *row,
                            },
                            res,
                        )
                    }
                };
                if let Err(err) = valid {
                    drop(owned_tx);
                    send_abort(transport, max_frame, err.to_string()).await;
                    return Err(err.into());
                }
                candidate_keys.push(key);
            }
            if scope_ref.validate_candidate.is_some() && !candidate_keys.is_empty() {
                let view = match read_candidate_view(
                    codec,
                    tx,
                    candidate_keys,
                    SyncValidationDirection::Outgoing,
                    scope_ref.candidate_tables(),
                )
                .await
                {
                    Ok(v) => v,
                    Err(err) => {
                        drop(owned_tx);
                        send_abort(transport, max_frame, err.to_string()).await;
                        return Err(err.into());
                    }
                };
                if let Err(err) = scope_ref.validate_candidates(view.as_ref()) {
                    drop(owned_tx);
                    send_abort(transport, max_frame, err.to_string()).await;
                    return Err(err.into());
                }
            }
        }

        planned_items.sort_by(|left, right| {
            let (lt, lr, lk) = item_sort_key(left);
            let (rt, rr, rk) = item_sort_key(right);
            catalog_order(lt)
                .cmp(&catalog_order(rt))
                .then_with(|| lt.cmp(rt))
                .then_with(|| lr.cmp(rr))
                .then_with(|| lk.cmp(&rk))
        });

        let mut catalog_stages: [LazySyncStage<'_, F>; 8] =
            from_fn(|_| LazySyncStage::new(stage_factory));
        let mut data_snapshot_stage = LazySyncStage::new(stage_factory);
        let mut data_change_stage = LazySyncStage::new(stage_factory);
        let is_disk_stage = !stage_factory.is_in_memory();

        let pull_respond_only = pull_only && role == SyncRole::Responder;
        let max_units = config.max_units_per_frame;
        let max_row_hist = config.max_row_history_bytes;
        let mut recv_counts = RecvCounts::default();
        let mut received_data_tables = BTreeSet::new();
        let max_send_bytes = if session_resumable {
            usize::MAX
        } else {
            config.max_session_bytes
        };
        let send_counts = if pull_respond_only {
            let res = if let Some((tx_half, rx_half)) = transport.split_duplex() {
                try_join(
                    send_planned_items(
                        tx_half,
                        &planned_items,
                        &mut local_dict,
                        max_units,
                        max_frame,
                        max_send_bytes,
                        sent_wire_total,
                    ),
                    receive_pull_phase_end(rx_half, max_units, &mut budget),
                )
                .await
            } else {
                match role {
                    SyncRole::Initiator => {
                        match send_planned_items(
                            &mut DirectTransportSender(transport),
                            &planned_items,
                            &mut local_dict,
                            max_units,
                            max_frame,
                            max_send_bytes,
                            sent_wire_total,
                        )
                        .await
                        {
                            Ok(s) => receive_pull_phase_end(
                                &mut DirectTransportReceiver(transport),
                                max_units,
                                &mut budget,
                            )
                            .await
                            .map(|()| (s, ())),
                            Err(e) => Err(e),
                        }
                    }
                    SyncRole::Responder => {
                        match receive_pull_phase_end(
                            &mut DirectTransportReceiver(transport),
                            max_units,
                            &mut budget,
                        )
                        .await
                        {
                            Ok(()) => send_planned_items(
                                &mut DirectTransportSender(transport),
                                &planned_items,
                                &mut local_dict,
                                max_units,
                                max_frame,
                                max_send_bytes,
                                sent_wire_total,
                            )
                            .await
                            .map(|s| (s, ())),
                            Err(e) => Err(e),
                        }
                    }
                }
            };
            match res {
                Ok((s, ())) => s,
                Err(err) => {
                    drop(owned_tx);
                    if !matches!(
                        err,
                        SyncError::Transport(_)
                            | SyncError::RemoteAbort(_)
                            | SyncError::UnexpectedMessage
                    ) {
                        send_abort(transport, max_frame, err.to_string()).await;
                    }
                    return Err(err);
                }
            }
        } else {
            let res = if let Some((tx_half, rx_half)) = transport.split_duplex() {
                try_join(
                    send_planned_items(
                        tx_half,
                        &planned_items,
                        &mut local_dict,
                        max_units,
                        max_frame,
                        max_send_bytes,
                        sent_wire_total,
                    ),
                    receive_planned_items(
                        rx_half,
                        &remote_dict,
                        max_units,
                        max_frame,
                        max_row_hist,
                        is_disk_stage,
                        scope.as_ref(),
                        None,
                        &mut catalog_stages,
                        &mut data_snapshot_stage,
                        &mut data_change_stage,
                        &mut received_data_tables,
                        &mut recv_counts,
                        &mut budget,
                    ),
                )
                .await
            } else {
                match role {
                    SyncRole::Initiator => {
                        match send_planned_items(
                            &mut DirectTransportSender(transport),
                            &planned_items,
                            &mut local_dict,
                            max_units,
                            max_frame,
                            max_send_bytes,
                            sent_wire_total,
                        )
                        .await
                        {
                            Ok(s) => receive_planned_items(
                                &mut DirectTransportReceiver(transport),
                                &remote_dict,
                                max_units,
                                max_frame,
                                max_row_hist,
                                is_disk_stage,
                                scope.as_ref(),
                                None,
                                &mut catalog_stages,
                                &mut data_snapshot_stage,
                                &mut data_change_stage,
                                &mut received_data_tables,
                                &mut recv_counts,
                                &mut budget,
                            )
                            .await
                            .map(|()| (s, ())),
                            Err(e) => Err(e),
                        }
                    }
                    SyncRole::Responder => {
                        match receive_planned_items(
                            &mut DirectTransportReceiver(transport),
                            &remote_dict,
                            max_units,
                            max_frame,
                            max_row_hist,
                            is_disk_stage,
                            scope.as_ref(),
                            None,
                            &mut catalog_stages,
                            &mut data_snapshot_stage,
                            &mut data_change_stage,
                            &mut received_data_tables,
                            &mut recv_counts,
                            &mut budget,
                        )
                        .await
                        {
                            Ok(()) => send_planned_items(
                                &mut DirectTransportSender(transport),
                                &planned_items,
                                &mut local_dict,
                                max_units,
                                max_frame,
                                max_send_bytes,
                                sent_wire_total,
                            )
                            .await
                            .map(|s| (s, ())),
                            Err(e) => Err(e),
                        }
                    }
                }
            };
            match res {
                Ok((s, ())) => s,
                Err(err) => {
                    drop(owned_tx);
                    if !matches!(
                        err,
                        SyncError::Transport(_)
                            | SyncError::RemoteAbort(_)
                            | SyncError::UnexpectedMessage
                    ) {
                        send_abort(transport, max_frame, err.to_string()).await;
                    }
                    return Err(err);
                }
            }
        };

        drop(owned_tx);
        sent_wire_total = sent_wire_total.saturating_add(send_counts.wire_bytes);

        let mut requests: Vec<(String, Uuid)> = Vec::new();
        let mut applied_snapshots = 0usize;
        let mut applied_changes = 0usize;

        if !pull_respond_only {
            for stage in &mut catalog_stages {
                stage.finish().await.map_err(SyncError::Staging)?;
            }
            data_snapshot_stage
                .finish()
                .await
                .map_err(SyncError::Staging)?;
            data_change_stage
                .finish()
                .await
                .map_err(SyncError::Staging)?;
        }
        if let Some(delta) = capture.as_deref_mut() {
            for stage in catalog_stages.iter_mut().chain([&mut data_snapshot_stage]) {
                delta.drain(stage).await.map_err(SyncError::Engine)?;
            }
            if data_change_stage.was_created() {
                return Err(SyncError::UnexpectedMessage);
            }
            if !is_disk_stage {
                budget.refund_working_set(recv_counts.working_set_charged);
            }
        } else if !pull_respond_only {
            if recv_counts.catalog_snapshots > 0 || recv_counts.catalog_changes > 0 {
                let mut created_catalog = Vec::with_capacity(8);
                for stage in catalog_stages {
                    created_catalog.push(stage);
                }
                if let Err(err) = sync_stage(|| {
                    apply_catalog_lazy_stages(engine, created_catalog, scope.as_mut(), &mut check)
                })
                .await
                {
                    let reason = format!("{err} (catalog batch)");
                    send_abort(transport, max_frame, reason).await;
                    return Err(err.into());
                }
                applied_snapshots += recv_counts.catalog_snapshots;
                applied_changes += recv_counts.catalog_changes;
            }
            if !received_data_tables.is_empty() {
                let tables_check = received_data_tables.clone();
                if let Err(err) = engine
                    .read_transaction(move |codec, tx| {
                        Box::pin(validate_data_tables_exist(codec, tx, tables_check))
                    })
                    .await
                {
                    send_abort(transport, max_frame, format!("{err} (data table check)")).await;
                    return Err(err.into());
                }
            }
            if data_snapshot_stage.was_created() {
                let applied = match apply_staged_data(
                    engine,
                    &mut data_snapshot_stage,
                    true,
                    scope.as_ref(),
                    None,
                    config.max_row_history_bytes,
                    &mut check,
                )
                .await
                {
                    Ok(a) => a,
                    Err(err) => {
                        send_abort(transport, max_frame, format!("{err} (data state batch)")).await;
                        return Err(err.into());
                    }
                };
                applied_snapshots += applied.snapshots;
                requests.extend(applied.requests);
            }
            if data_change_stage.was_created() {
                let applied = match apply_staged_data(
                    engine,
                    &mut data_change_stage,
                    false,
                    scope.as_ref(),
                    None,
                    config.max_row_history_bytes,
                    &mut check,
                )
                .await
                {
                    Ok(a) => a,
                    Err(err) => {
                        send_abort(transport, max_frame, format!("{err} (data change batch)"))
                            .await;
                        return Err(err.into());
                    }
                };
                applied_changes += applied.changes;
                requests.extend(applied.requests);
            }
            if !is_disk_stage {
                budget.refund_working_set(recv_counts.working_set_charged);
            }
        }

        requests.sort_unstable();
        requests.dedup();
        let remote_requests = match role {
            SyncRole::Initiator => {
                sent_wire_total = sent_wire_total.saturating_add(
                    send_snapshot_requests(transport, &requests, max_units, max_frame).await?,
                );
                receive_snapshot_requests(transport, max_units, &mut budget).await?
            }
            SyncRole::Responder => {
                let remote = receive_snapshot_requests(transport, max_units, &mut budget).await?;
                sent_wire_total = sent_wire_total.saturating_add(
                    send_snapshot_requests(transport, &requests, max_units, max_frame).await?,
                );
                remote
            }
        };
        if receiving_only && !remote_requests.is_empty() {
            return Err(SyncError::UnexpectedMessage);
        }

        let recovery_items = if remote_requests.is_empty() {
            Vec::new()
        } else {
            let owned_rtx = if pinned_tx.is_none() {
                Some(engine.kernel().read_transaction().await?)
            } else {
                None
            };
            let rtx = pinned_tx
                .or(owned_rtx.as_ref())
                .expect("pinned or owned tx");
            let mut out = Vec::with_capacity(remote_requests.len());
            for (table, row) in remote_requests {
                if scope.as_ref().is_some_and(|s| !s.permits_address(&table)) {
                    drop(owned_rtx);
                    return Err(SyncError::Engine(EngineError::InvalidQuery(
                        "Recovery request outside table scope",
                    )));
                }
                let summary = engine
                    .reconciler()
                    .row_sync_summary(rtx, &table, row)
                    .await?;
                if let Some(summary) = summary {
                    let metadata = engine
                        .reconciler()
                        .export_metadata(rtx, &table, row)
                        .await?;
                    if summary.deleted {
                        out.push(PlannedItem::Tombstone {
                            table,
                            row,
                            digest: summary.digest,
                            metadata,
                        });
                    } else {
                        let state = engine
                            .reconciler()
                            .export_state(rtx, &table, row, config.max_row_history_bytes)
                            .await?
                            .unwrap_or_default();
                        out.push(PlannedItem::Snapshot {
                            table,
                            row,
                            digest: summary.digest,
                            state,
                            metadata,
                        });
                    }
                }
            }
            drop(owned_rtx);
            if let Some(scope_ref) = scope.as_ref()
                && !out.is_empty()
            {
                let mut candidate_keys = Vec::with_capacity(out.len());
                for item in &out {
                    let (key, valid) = match item {
                        PlannedItem::Snapshot {
                            table,
                            row,
                            state,
                            metadata,
                            ..
                        } => {
                            let mut s = scope_ref.clone();
                            let res = s
                                .validate_payload(engine, table, *row, &[state], metadata)
                                .await;
                            (
                                SyncKey::Row {
                                    table: table.clone(),
                                    row: *row,
                                },
                                res,
                            )
                        }
                        PlannedItem::Tombstone {
                            table,
                            row,
                            metadata,
                            ..
                        } => {
                            let mut s = scope_ref.clone();
                            let res = s.validate_payload(engine, table, *row, &[], metadata).await;
                            (
                                SyncKey::Row {
                                    table: table.clone(),
                                    row: *row,
                                },
                                res,
                            )
                        }
                        PlannedItem::Delta {
                            table,
                            row,
                            payload,
                            ..
                        } => {
                            let mut s = scope_ref.clone();
                            let res = s
                                .validate_payload(engine, table, *row, &[payload], &[])
                                .await;
                            (
                                SyncKey::Row {
                                    table: table.clone(),
                                    row: *row,
                                },
                                res,
                            )
                        }
                    };
                    if let Err(err) = valid {
                        send_abort(transport, max_frame, err.to_string()).await;
                        return Err(err.into());
                    }
                    candidate_keys.push(key);
                }
                if scope_ref.validate_candidate.is_some() {
                    let candidate_tables = scope_ref.candidate_tables();
                    let owned_vtx = if pinned_tx.is_none() {
                        Some(engine.kernel().read_transaction().await?)
                    } else {
                        None
                    };
                    let vtx = pinned_tx
                        .or(owned_vtx.as_ref())
                        .expect("pinned or owned tx");
                    let view = read_candidate_view(
                        engine.reconciler(),
                        vtx,
                        candidate_keys,
                        SyncValidationDirection::Outgoing,
                        candidate_tables,
                    )
                    .await;
                    drop(owned_vtx);
                    match view {
                        Ok(v) => {
                            if let Err(err) = scope_ref.validate_candidates(v.as_ref()) {
                                send_abort(transport, max_frame, err.to_string()).await;
                                return Err(err.into());
                            }
                        }
                        Err(err) => {
                            send_abort(transport, max_frame, err.to_string()).await;
                            return Err(err.into());
                        }
                    }
                }
            }
            out
        };

        let expected_recovery: BTreeSet<(String, Uuid)> = requests.iter().cloned().collect();
        let mut rec_stage = LazySyncStage::new(stage_factory);
        let mut rec_dict = TableDictWriter::default();
        let mut rec_recv_counts = RecvCounts::default();
        let mut rec_tables = BTreeSet::new();
        let rec_sent = if pull_respond_only {
            let res = if let Some((tx_half, rx_half)) = transport.split_duplex() {
                try_join(
                    send_planned_items(
                        tx_half,
                        &recovery_items,
                        &mut rec_dict,
                        max_units,
                        max_frame,
                        max_send_bytes,
                        sent_wire_total,
                    ),
                    receive_pull_phase_end(rx_half, max_units, &mut budget),
                )
                .await
            } else {
                match role {
                    SyncRole::Initiator => {
                        match send_planned_items(
                            &mut DirectTransportSender(transport),
                            &recovery_items,
                            &mut rec_dict,
                            max_units,
                            max_frame,
                            max_send_bytes,
                            sent_wire_total,
                        )
                        .await
                        {
                            Ok(s) => receive_pull_phase_end(
                                &mut DirectTransportReceiver(transport),
                                max_units,
                                &mut budget,
                            )
                            .await
                            .map(|()| (s, ())),
                            Err(e) => Err(e),
                        }
                    }
                    SyncRole::Responder => {
                        match receive_pull_phase_end(
                            &mut DirectTransportReceiver(transport),
                            max_units,
                            &mut budget,
                        )
                        .await
                        {
                            Ok(()) => send_planned_items(
                                &mut DirectTransportSender(transport),
                                &recovery_items,
                                &mut rec_dict,
                                max_units,
                                max_frame,
                                max_send_bytes,
                                sent_wire_total,
                            )
                            .await
                            .map(|s| (s, ())),
                            Err(e) => Err(e),
                        }
                    }
                }
            };
            match res {
                Ok((s, ())) => s,
                Err(err) => {
                    if !matches!(
                        err,
                        SyncError::Transport(_)
                            | SyncError::RemoteAbort(_)
                            | SyncError::UnexpectedMessage
                    ) {
                        send_abort(transport, max_frame, err.to_string()).await;
                    }
                    return Err(err);
                }
            }
        } else {
            let mut dummy_cat: [LazySyncStage<'_, F>; 8] =
                from_fn(|_| LazySyncStage::new(stage_factory));
            let mut dummy_chg = LazySyncStage::new(stage_factory);
            let dummy_dict = TableDictReader::default();
            let res = if let Some((tx_half, rx_half)) = transport.split_duplex() {
                try_join(
                    send_planned_items(
                        tx_half,
                        &recovery_items,
                        &mut rec_dict,
                        max_units,
                        max_frame,
                        max_send_bytes,
                        sent_wire_total,
                    ),
                    receive_planned_items(
                        rx_half,
                        &dummy_dict,
                        max_units,
                        max_frame,
                        max_row_hist,
                        is_disk_stage,
                        scope.as_ref(),
                        Some(&expected_recovery),
                        &mut dummy_cat,
                        &mut rec_stage,
                        &mut dummy_chg,
                        &mut rec_tables,
                        &mut rec_recv_counts,
                        &mut budget,
                    ),
                )
                .await
            } else {
                match role {
                    SyncRole::Initiator => {
                        match send_planned_items(
                            &mut DirectTransportSender(transport),
                            &recovery_items,
                            &mut rec_dict,
                            max_units,
                            max_frame,
                            max_send_bytes,
                            sent_wire_total,
                        )
                        .await
                        {
                            Ok(s) => receive_planned_items(
                                &mut DirectTransportReceiver(transport),
                                &dummy_dict,
                                max_units,
                                max_frame,
                                max_row_hist,
                                is_disk_stage,
                                scope.as_ref(),
                                Some(&expected_recovery),
                                &mut dummy_cat,
                                &mut rec_stage,
                                &mut dummy_chg,
                                &mut rec_tables,
                                &mut rec_recv_counts,
                                &mut budget,
                            )
                            .await
                            .map(|()| (s, ())),
                            Err(e) => Err(e),
                        }
                    }
                    SyncRole::Responder => {
                        match receive_planned_items(
                            &mut DirectTransportReceiver(transport),
                            &dummy_dict,
                            max_units,
                            max_frame,
                            max_row_hist,
                            is_disk_stage,
                            scope.as_ref(),
                            Some(&expected_recovery),
                            &mut dummy_cat,
                            &mut rec_stage,
                            &mut dummy_chg,
                            &mut rec_tables,
                            &mut rec_recv_counts,
                            &mut budget,
                        )
                        .await
                        {
                            Ok(()) => send_planned_items(
                                &mut DirectTransportSender(transport),
                                &recovery_items,
                                &mut rec_dict,
                                max_units,
                                max_frame,
                                max_send_bytes,
                                sent_wire_total,
                            )
                            .await
                            .map(|s| (s, ())),
                            Err(e) => Err(e),
                        }
                    }
                }
            };
            match res {
                Ok((s, ())) => s,
                Err(err) => {
                    if !matches!(
                        err,
                        SyncError::Transport(_)
                            | SyncError::RemoteAbort(_)
                            | SyncError::UnexpectedMessage
                    ) {
                        send_abort(transport, max_frame, err.to_string()).await;
                    }
                    return Err(err);
                }
            }
        };
        sent_wire_total = sent_wire_total.saturating_add(rec_sent.wire_bytes);

        let mut seen_recovery = BTreeSet::new();
        if rec_stage.was_created() {
            rec_stage.finish().await.map_err(SyncError::Staging)?;
            let applied = match apply_staged_data(
                engine,
                &mut rec_stage,
                true,
                scope.as_ref(),
                Some((&expected_recovery, &mut seen_recovery)),
                config.max_row_history_bytes,
                &mut check,
            )
            .await
            {
                Ok(a) => a,
                Err(err) => {
                    send_abort(transport, max_frame, format!("{err} (recovery batch)")).await;
                    return Err(err.into());
                }
            };
            applied_snapshots += applied.snapshots;
            if !is_disk_stage {
                budget.refund_working_set(rec_recv_counts.working_set_charged);
            }
        }
        if !pull_respond_only && seen_recovery.len() != expected_recovery.len() {
            let reason = String::from("incomplete snapshot recovery");
            send_abort(transport, max_frame, reason.clone()).await;
            return Err(SyncError::Protocol(reason));
        }

        total.received_snapshots += applied_snapshots;
        total.received_tombstones += recv_counts.tombstones + rec_recv_counts.tombstones;
        total.received_units = total.received_snapshots;
        total.received_changes += applied_changes;
        total.sent_snapshots += send_counts.snapshots + rec_sent.snapshots;
        total.sent_tombstones += send_counts.tombstones + rec_sent.tombstones;
        total.sent_units = total.sent_snapshots + total.sent_tombstones;
        total.sent_changes += send_counts.changes + rec_sent.changes;
        total.pages_completed += 1;

        if !page_has_more {
            match role {
                SyncRole::Initiator => {
                    send_message(transport, max_frame, &SyncMessage::Done).await?;
                    let msg = receive_done_or_phase(transport, &mut budget).await?;
                    if msg != SyncMessage::Done {
                        return Err(SyncError::UnexpectedMessage);
                    }
                }
                SyncRole::Responder => {
                    let msg = receive_done_or_phase(transport, &mut budget).await?;
                    if msg != SyncMessage::Done {
                        return Err(SyncError::UnexpectedMessage);
                    }
                    send_message(transport, max_frame, &SyncMessage::Done).await?;
                }
            }
            if let Some(c) = cursor.as_deref_mut() {
                c.next_after = None;
                c.complete = true;
            }
            total.completed = true;
            return Ok(total);
        }

        let local_pause = session_resumable
            && (budget.session_wire_bytes() >= config.max_session_bytes * 3 / 4
                || sent_wire_total >= config.max_session_bytes * 3 / 4
                || config
                    .max_session_bytes
                    .saturating_sub(budget.session_wire_bytes())
                    < max_frame.saturating_mul(2));
        let local_cont = SyncMessage::PageContinue {
            next_after: common_end.clone(),
            pause: local_pause,
        };
        let remote_cont = match role {
            SyncRole::Initiator => {
                send_message(transport, max_frame, &local_cont).await?;
                receive_done_or_phase(transport, &mut budget).await?
            }
            SyncRole::Responder => {
                let remote = receive_done_or_phase(transport, &mut budget).await?;
                send_message(transport, max_frame, &local_cont).await?;
                remote
            }
        };
        let SyncMessage::PageContinue {
            pause: remote_pause,
            ..
        } = remote_cont
        else {
            return Err(SyncError::UnexpectedMessage);
        };
        current_cursor = common_end;
        if local_pause || remote_pause {
            if let Some(c) = cursor.as_deref_mut() {
                c.next_after = current_cursor;
                c.complete = false;
            }
            total.completed = false;
            return Ok(total);
        }
    }
}

const fn item_sort_key(item: &PlannedItem) -> (&str, &Uuid, u8) {
    match item {
        PlannedItem::Tombstone { table, row, .. } => (table.as_str(), row, 0),
        PlannedItem::Snapshot { table, row, .. } => (table.as_str(), row, 1),
        PlannedItem::Delta { table, row, .. } => (table.as_str(), row, 2),
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "streaming sender interns tables, batches tombstones, and chunks state/deltas"
)]
async fn send_planned_items<E>(
    sender: &mut dyn SyncSender<E>,
    items: &[PlannedItem],
    dict: &mut TableDictWriter,
    max_units: usize,
    max_frame: usize,
    max_session_bytes: usize,
    wire_base: usize,
) -> Result<SendCounts, SyncError<E>>
where
    E: Display + MaybeSend,
{
    let mut counts = SendCounts::default();
    let mut tombstones = Vec::new();
    let flush_dict = async |sender: &mut dyn SyncSender<E>,
                            dict: &mut TableDictWriter,
                            counts: &mut SendCounts| {
        let pending = dict.take_pending();
        if !pending.is_empty() {
            for frame in batch_frames(&pending, max_units, max_frame, SyncMessage::TableDictionary)
                .map_err(SyncError::Protocol)?
            {
                let sent = send_message_on(sender, max_frame, &frame).await?;
                counts.wire_bytes = counts.wire_bytes.saturating_add(sent);
                if wire_base.saturating_add(counts.wire_bytes) > max_session_bytes {
                    return Err(SyncError::SessionTooLarge {
                        size: wire_base.saturating_add(counts.wire_bytes),
                        max: max_session_bytes,
                    });
                }
            }
        }
        Ok::<(), SyncError<E>>(())
    };
    let flush_tombstones = async |sender: &mut dyn SyncSender<E>,
                                  tombstones: &mut Vec<WireTombstone>,
                                  counts: &mut SendCounts| {
        if !tombstones.is_empty() {
            for frame in batch_frames(
                tombstones,
                max_units,
                max_frame,
                SyncMessage::TombstoneBatch,
            )
            .map_err(SyncError::Protocol)?
            {
                let sent = send_message_on(sender, max_frame, &frame).await?;
                counts.wire_bytes = counts.wire_bytes.saturating_add(sent);
                if wire_base.saturating_add(counts.wire_bytes) > max_session_bytes {
                    return Err(SyncError::SessionTooLarge {
                        size: wire_base.saturating_add(counts.wire_bytes),
                        max: max_session_bytes,
                    });
                }
            }
            tombstones.clear();
        }
        Ok::<(), SyncError<E>>(())
    };

    for item in items {
        match item {
            PlannedItem::Tombstone {
                table,
                row,
                digest,
                metadata,
            } => {
                let table_id = dict.intern(table).map_err(SyncError::Protocol)?;
                flush_dict(sender, dict, &mut counts).await?;
                tombstones.push(WireTombstone {
                    table_id,
                    row: *row,
                    digest: *digest,
                    metadata: metadata.clone(),
                });
                counts.tombstones += 1;
                if tombstones.len() >= max_units {
                    flush_tombstones(sender, &mut tombstones, &mut counts).await?;
                }
            }
            PlannedItem::Snapshot {
                table,
                row,
                digest,
                state,
                metadata,
            } => {
                flush_tombstones(sender, &mut tombstones, &mut counts).await?;
                let table_id = dict.intern(table).map_err(SyncError::Protocol)?;
                flush_dict(sender, dict, &mut counts).await?;
                let chunks = chunk_state_unit(table_id, *row, *digest, state, metadata, max_frame)
                    .map_err(SyncError::Protocol)?;
                for frame in batch_frames(&chunks, max_units, max_frame, SyncMessage::StateChunks)
                    .map_err(SyncError::Protocol)?
                {
                    let sent = send_message_on(sender, max_frame, &frame).await?;
                    counts.wire_bytes = counts.wire_bytes.saturating_add(sent);
                    if wire_base.saturating_add(counts.wire_bytes) > max_session_bytes {
                        return Err(SyncError::SessionTooLarge {
                            size: wire_base.saturating_add(counts.wire_bytes),
                            max: max_session_bytes,
                        });
                    }
                }
                counts.snapshots += 1;
            }
            PlannedItem::Delta {
                table,
                row,
                id,
                payload,
            } => {
                flush_tombstones(sender, &mut tombstones, &mut counts).await?;
                let table_id = dict.intern(table).map_err(SyncError::Protocol)?;
                flush_dict(sender, dict, &mut counts).await?;
                let chunks = chunk_delta(table_id, *row, id, payload, max_frame)
                    .map_err(SyncError::Protocol)?;
                for frame in batch_frames(&chunks, max_units, max_frame, SyncMessage::DeltaChunks)
                    .map_err(SyncError::Protocol)?
                {
                    let sent = send_message_on(sender, max_frame, &frame).await?;
                    counts.wire_bytes = counts.wire_bytes.saturating_add(sent);
                    if wire_base.saturating_add(counts.wire_bytes) > max_session_bytes {
                        return Err(SyncError::SessionTooLarge {
                            size: wire_base.saturating_add(counts.wire_bytes),
                            max: max_session_bytes,
                        });
                    }
                }
                counts.changes += 1;
            }
        }
    }
    flush_tombstones(sender, &mut tombstones, &mut counts).await?;
    counts.wire_bytes = counts
        .wire_bytes
        .saturating_add(send_message_on(sender, max_frame, &SyncMessage::PhaseEnd).await?);
    Ok(counts)
}

async fn receive_pull_phase_end<E>(
    receiver: &mut dyn SyncReceiver<E>,
    max_units: usize,
    budget: &mut ReceiveBudget,
) -> Result<(), SyncError<E>>
where
    E: Display + MaybeSend,
{
    let frame = receiver
        .receive_frame()
        .await
        .map_err(SyncError::Transport)?;
    let (message, ws) = budget.decode_and_charge(&frame)?;
    check_item_count_raw(&message, max_units)?;
    budget.refund_working_set(ws);
    match message {
        SyncMessage::PhaseEnd => Ok(()),
        other => Err(unexpected_or_abort(other)),
    }
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "streaming receiver stages records lazily with chunk reassembly"
)]
async fn receive_planned_items<E, F>(
    receiver: &mut dyn SyncReceiver<E>,
    initial_dict: &TableDictReader,
    max_units: usize,
    _max_frame: usize,
    max_row_history_bytes: usize,
    is_disk_stage: bool,
    scope: Option<&TableScope<'_>>,
    expected_recovery: Option<&BTreeSet<(String, Uuid)>>,
    catalog_stages: &mut [LazySyncStage<'_, F>; 8],
    data_snapshot_stage: &mut LazySyncStage<'_, F>,
    data_change_stage: &mut LazySyncStage<'_, F>,
    received_data_tables: &mut BTreeSet<String>,
    counts: &mut RecvCounts,
    budget: &mut ReceiveBudget,
) -> Result<(), SyncError<E>>
where
    E: Display + MaybeSend,
    F: SyncStageFactory,
{
    let mut local_dict = TableDictReader::default();
    let mut state_asm = StateChunkReassembler::new(max_row_history_bytes);
    let mut delta_asm = DeltaChunkReassembler::new(max_row_history_bytes);
    let mut current_changes: Vec<SyncIncrementalChange> = Vec::new();
    let mut current_change_key: Option<(String, Uuid)> = None;
    let recovery_mode = expected_recovery.is_some();

    let resolve_table = |id: u32, local: &TableDictReader| -> Result<String, SyncError<E>> {
        if let Ok(name) = local.resolve(id) {
            return Ok(String::from(name));
        }
        initial_dict
            .resolve(id)
            .map(String::from)
            .map_err(SyncError::Protocol)
    };

    loop {
        let frame = receiver
            .receive_frame()
            .await
            .map_err(SyncError::Transport)?;
        let (message, ws) = budget.decode_and_charge(&frame)?;
        check_item_count_raw(&message, max_units)?;
        if is_disk_stage {
            budget.refund_working_set(ws);
        } else {
            counts.working_set_charged = counts.working_set_charged.saturating_add(ws);
        }

        match message {
            SyncMessage::TableDictionary(defs) => {
                local_dict
                    .insert_entries(defs)
                    .map_err(SyncError::Protocol)?;
            }
            SyncMessage::TombstoneBatch(items) => {
                for item in items {
                    let table = resolve_table(item.table_id, &local_dict)?;
                    validate_history_row_address(&table, &item.row)?;
                    if let Some(scope) = scope
                        && !scope.permits_address(&table)
                    {
                        return Err(SyncError::Engine(EngineError::InvalidQuery(
                            "Tombstone outside table scope",
                        )));
                    }
                    let order = catalog_order(&table);
                    if recovery_mode && order < 4 {
                        return Err(SyncError::Protocol(String::from(
                            "unexpected catalog record during recovery",
                        )));
                    }
                    let unit = SyncStateUnit::with_digest(
                        SyncKey::Row {
                            table: table.clone(),
                            row: item.row,
                        },
                        Vec::new(),
                        item.metadata,
                        item.digest,
                    );
                    let record = postcard::to_allocvec(&StagedRecord::State(unit))
                        .map_err(|e| SyncError::Protocol(e.to_string()))?;
                    if order < 4 {
                        catalog_stages[order as usize]
                            .append(record)
                            .await
                            .map_err(SyncError::Staging)?;
                        counts.catalog_snapshots += 1;
                    } else {
                        received_data_tables.insert(table);
                        data_snapshot_stage
                            .append(record)
                            .await
                            .map_err(SyncError::Staging)?;
                        counts.data_snapshots += 1;
                    }
                    counts.tombstones += 1;
                }
            }
            SyncMessage::StateChunks(chunks) => {
                for chunk in chunks {
                    let table = resolve_table(chunk.table_id, &local_dict)?;
                    validate_history_row_address(&table, &chunk.row)?;
                    if let Some(unit) = state_asm
                        .push(&table, &chunk)
                        .map_err(SyncError::Protocol)?
                    {
                        let unit_table = {
                            let SyncKey::Row { table, .. } = &unit.key;
                            table.clone()
                        };
                        if let Some(scope) = scope
                            && !scope.permits_address(&unit_table)
                        {
                            return Err(SyncError::Engine(EngineError::InvalidQuery(
                                "State outside table scope",
                            )));
                        }
                        let order = catalog_order(&unit_table);
                        if recovery_mode && order < 4 {
                            return Err(SyncError::Protocol(String::from(
                                "unexpected catalog record during recovery",
                            )));
                        }
                        let record = postcard::to_allocvec(&StagedRecord::State(unit))
                            .map_err(|e| SyncError::Protocol(e.to_string()))?;
                        if order < 4 {
                            catalog_stages[order as usize]
                                .append(record)
                                .await
                                .map_err(SyncError::Staging)?;
                            counts.catalog_snapshots += 1;
                        } else {
                            received_data_tables.insert(unit_table);
                            data_snapshot_stage
                                .append(record)
                                .await
                                .map_err(SyncError::Staging)?;
                            counts.data_snapshots += 1;
                        }
                    }
                }
            }
            SyncMessage::DeltaChunks(chunks) => {
                if expected_recovery.is_some() {
                    return Err(SyncError::Protocol(String::from(
                        "unexpected delta during recovery",
                    )));
                }
                for chunk in chunks {
                    let table = resolve_table(chunk.table_id, &local_dict)?;
                    validate_history_row_address(&table, &chunk.row)?;
                    if let Some(change) =
                        delta_asm.push(&table, chunk).map_err(SyncError::Protocol)?
                    {
                        if let Some(scope) = scope
                            && !scope.permits_address(&change.table)
                        {
                            return Err(SyncError::Engine(EngineError::InvalidQuery(
                                "Delta outside table scope",
                            )));
                        }
                        let order = catalog_order(&change.table);
                        if order < 4 {
                            let record =
                                postcard::to_allocvec(&StagedRecord::Changes(vec![change]))
                                    .map_err(|e| SyncError::Protocol(e.to_string()))?;
                            catalog_stages[4 + order as usize]
                                .append(record)
                                .await
                                .map_err(SyncError::Staging)?;
                            counts.catalog_changes += 1;
                        } else {
                            received_data_tables.insert(change.table.clone());
                            let key = (change.table.clone(), change.row);
                            if current_change_key.as_ref().is_some_and(|prev| prev != &key) {
                                let record = postcard::to_allocvec(&StagedRecord::Changes(take(
                                    &mut current_changes,
                                )))
                                .map_err(|e| SyncError::Protocol(e.to_string()))?;
                                data_change_stage
                                    .append(record)
                                    .await
                                    .map_err(SyncError::Staging)?;
                            }
                            current_change_key = Some(key);
                            current_changes.push(change);
                            counts.data_changes += 1;
                        }
                    }
                }
            }
            SyncMessage::PhaseEnd => {
                if state_asm.has_pending() || delta_asm.has_pending() {
                    return Err(SyncError::Protocol(String::from(
                        "incomplete chunked record at phase end",
                    )));
                }
                if !current_changes.is_empty() {
                    let record = postcard::to_allocvec(&StagedRecord::Changes(current_changes))
                        .map_err(|e| SyncError::Protocol(e.to_string()))?;
                    data_change_stage
                        .append(record)
                        .await
                        .map_err(SyncError::Staging)?;
                }
                return Ok(());
            }
            other => return Err(unexpected_or_abort(other)),
        }
    }
}

#[derive(Serialize, Deserialize)]
enum StagedRecord {
    State(SyncStateUnit),
    Changes(Vec<SyncIncrementalChange>),
}

/// Computes the canonical history revision inside one caller-pinned read transaction.
///
/// # Errors
///
/// Returns an error for storage or summary decoding failure.
pub async fn history_revision_in_tx<R, T>(
    codec: &R,
    transaction: &T,
) -> Result<HistoryRevision, EngineError>
where
    R: SyncRowCodec,
    T: ReadTransaction,
{
    let mut tables = CATALOG_TABLES
        .iter()
        .map(|t| String::from(*t))
        .collect::<Vec<_>>();
    tables.extend(active_table_names(transaction, codec).await?);
    tables.sort_unstable();
    tables.dedup();
    let mut entries = Vec::new();
    for table in tables {
        for (row, digest) in codec.row_digests(transaction, &table).await? {
            entries.push((
                SyncKey::Row {
                    table: table.clone(),
                    row,
                },
                digest,
            ));
        }
    }
    entries.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    entries.dedup_by(|left, right| left.0 == right.0);
    Ok(history_revision_from_digests(
        entries.iter().map(|(key, digest)| (key, *digest)),
    ))
}

async fn validate_data_tables_exist<R, T>(
    codec: &R,
    transaction: &T,
    tables: BTreeSet<String>,
) -> Result<(), EngineError>
where
    R: SyncRowCodec,
    T: ReadTransaction,
{
    let mut table_names = BTreeSet::new();
    let rows = codec.scan_row_states(transaction, ENGINE_TABLES_STORAGE);
    pin_mut!(rows);
    while let Some(state) = rows.next().await {
        let (_, value, deleted) = state?;
        if deleted {
            continue;
        }
        if let Some(name) = value.values.first().and_then(Value::as_text) {
            table_names.insert(name.to_string());
        }
    }
    for table in tables {
        if catalog_order(&table) == 4
            && !table_names.contains(&table)
            && codec
                .table_drop_events(transaction, &table)
                .await?
                .is_empty()
        {
            return Err(EngineError::custom(format!(
                "Incomplete catalog: data table {table} has no definition"
            )));
        }
    }
    Ok(())
}

/// Computes the canonical history revision from persisted summaries in one read transaction.
///
/// # Errors
///
/// Returns an error for storage or summary decoding failure.
pub async fn history_revision_for<K, R>(
    engine: &Engine<K, R>,
) -> Result<HistoryRevision, EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    let entries = sync_manifest_via_digests(engine).await?;
    Ok(history_revision_from_digests(
        entries.iter().map(|(key, digest)| (key, *digest)),
    ))
}

async fn sync_manifest_via_digests<K, R>(
    engine: &Engine<K, R>,
) -> Result<Vec<(SyncKey, StateDigest)>, EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    engine
        .read_transaction(|codec, transaction| {
            Box::pin(async move {
                let mut tables = CATALOG_TABLES
                    .iter()
                    .map(|t| String::from(*t))
                    .collect::<Vec<_>>();
                tables.extend(active_table_names(transaction, codec).await?);
                tables.sort_unstable();
                tables.dedup();
                let mut entries = Vec::new();
                for table in tables {
                    for (row, digest) in codec.row_digests(transaction, &table).await? {
                        entries.push((
                            SyncKey::Row {
                                table: table.clone(),
                                row,
                            },
                            digest,
                        ));
                    }
                }
                entries.sort_unstable_by(|left, right| left.0.cmp(&right.0));
                entries.dedup_by(|left, right| left.0 == right.0);
                Ok(entries)
            })
        })
        .await
}

/// Builds the canonical manifest of all persisted rows and digests.
///
/// # Errors
///
/// Returns an error on storage or digest failure.
pub async fn sync_manifest_for<K, R>(engine: &Engine<K, R>) -> Result<SyncManifest, EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    Ok(SyncManifest {
        entries: sync_manifest_via_digests(engine).await?,
    })
}

/// Returns whether all catalog history tables are empty.
///
/// # Errors
///
/// Returns an error on storage failure.
pub async fn catalog_history_is_empty_for<K, R>(engine: &Engine<K, R>) -> Result<bool, EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    engine
        .read_transaction(|codec, transaction| {
            Box::pin(catalog_history_is_empty(codec, transaction))
        })
        .await
}

async fn catalog_history_is_empty<T, R>(codec: &R, transaction: &T) -> Result<bool, EngineError>
where
    T: ReadTransaction,
    R: SyncRowCodec,
{
    for table in CATALOG_TABLES {
        let rows = codec.row_ids(transaction, table);
        pin_mut!(rows);
        if rows.next().await.transpose()?.is_some() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Publishes staged initial history when the destination has no retained history.
///
/// # Errors
///
/// Returns an error if the destination has history, admission fails, or storage fails.
pub async fn publish_initial_history_for<K, R, S, C, Q, U, E>(
    engine: &Engine<K, R>,
    staged: &Engine<S, C>,
    max_bytes: usize,
    origin: engine::CommitOrigin,
    check: Q,
) -> Result<(), SyncError<E>>
where
    K: Kernel,
    R: SyncRowCodec,
    S: Kernel,
    C: SyncRowCodec,
    Q: FnOnce() -> U + MaybeSend,
    U: Future<Output = Result<(), String>> + MaybeSend,
    E: MaybeSend,
{
    sync_stage(|| {
        publish_initial_history_with(
            engine,
            staged,
            max_bytes,
            origin,
            Publication::Initial(None),
            |transaction| {
                transaction.commit_checked(|| async { check().await.map_err(SyncError::PreApply) })
            },
        )
    })
    .await
}

/// Reads the persisted initial restore tag, if present.
///
/// # Errors
///
/// Returns an error on storage failure.
pub async fn initial_restore_tag_for<K, R>(
    engine: &Engine<K, R>,
) -> Result<Option<Vec<u8>>, EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    engine
        .read_transaction(|_, transaction| {
            Box::pin(transaction.get_bytes(ENGINE_INITIAL_RESTORE_STORAGE, &[]))
        })
        .await
}

/// Reads the local-only sync frontier saved under `key`. An empty key is the restore tag.
///
/// # Errors
///
/// Returns an error on storage failure.
pub async fn sync_frontier_for<K, R>(
    engine: &Engine<K, R>,
    key: &[u8],
) -> Result<Option<Vec<u8>>, EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    let key = key.to_vec();
    engine
        .read_transaction(|_, transaction| {
            Box::pin(async move {
                transaction
                    .get_bytes(ENGINE_INITIAL_RESTORE_STORAGE, &key)
                    .await
            })
        })
        .await
}

/// Saves a local-only sync frontier. It is not part of exported history and wakes nothing.
///
/// # Errors
///
/// Returns an error on storage or transaction failure.
pub async fn save_sync_frontier_for<K, R>(
    engine: &Engine<K, R>,
    key: &[u8],
    frontier: Vec<u8>,
) -> Result<(), EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    let mut retries = 7;
    loop {
        let (key, frontier) = (key.to_vec(), frontier.clone());
        let result = engine
            .mutate_tables_with_commit(
                &[],
                move |_, transaction| {
                    Box::pin(async move {
                        transaction.set_commit_origin(engine::CommitOrigin::LocalMetadata);
                        transaction
                            .ensure_table(ENGINE_INITIAL_RESTORE_STORAGE)
                            .await?;
                        transaction
                            .put_bytes(ENGINE_INITIAL_RESTORE_STORAGE, key, frontier)
                            .await?;
                        Ok(((), MutationSummary::default()))
                    })
                },
                |()| Ok(()),
                engine::WriteTransaction::commit,
            )
            .await;
        if !matches!(result, Err(EngineError::TransactionConflict)) || retries == 0 {
            return result;
        }
        retries -= 1;
    }
}

/// Replaces the persisted initial restore tag when it matches `expected`.
///
/// # Errors
///
/// Returns an error on storage or transaction failure.
pub async fn replace_initial_restore_tag_for<K, R>(
    engine: &Engine<K, R>,
    expected: Option<Vec<u8>>,
    tag: Vec<u8>,
) -> Result<bool, EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    replace_initial_restore_tag_checked_for(engine, expected, tag, || Ok(())).await
}

/// Replaces the persisted initial restore tag with an admission check.
///
/// # Errors
///
/// Returns an error on admission, storage, or transaction failure.
#[allow(
    clippy::future_not_send,
    reason = "check closure is MaybeSend and only used in commit callback which is Send on native targets"
)]
pub async fn replace_initial_restore_tag_checked_for<K, R, Q>(
    engine: &Engine<K, R>,
    expected: Option<Vec<u8>>,
    tag: Vec<u8>,
    check: Q,
) -> Result<bool, EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
    Q: Fn() -> Result<(), String> + MaybeSend,
{
    let mut retries = 7;
    loop {
        let expected = expected.clone();
        let tag = tag.clone();
        let result = engine
            .mutate_tables_with_commit(
                &[],
                move |_, transaction| {
                    Box::pin(async move {
                        transaction.set_commit_origin(engine::CommitOrigin::LocalMetadata);
                        let current = transaction
                            .get_bytes(ENGINE_INITIAL_RESTORE_STORAGE, &[])
                            .await?;
                        if current != expected {
                            return Ok((false, MutationSummary::default()));
                        }
                        transaction
                            .ensure_table(ENGINE_INITIAL_RESTORE_STORAGE)
                            .await?;
                        transaction
                            .put_bytes(ENGINE_INITIAL_RESTORE_STORAGE, Vec::new(), tag)
                            .await?;
                        Ok((true, MutationSummary::default()))
                    })
                },
                |_| Ok(()),
                |transaction| {
                    let active = check().map_err(EngineError::Custom);
                    async move {
                        if let Err(error) = active {
                            transaction.rollback().await?;
                            return Err(error);
                        }
                        transaction.commit().await
                    }
                },
            )
            .await;
        if !matches!(result, Err(EngineError::TransactionConflict)) || retries == 0 {
            return result;
        }
        retries -= 1;
    }
}

/// Restores staged initial history together with its local restore tag.
///
/// # Errors
///
/// Returns an error if the destination has history, admission fails, or storage fails.
pub async fn restore_initial_history_for<K, R, S, C, Q, E>(
    engine: &Engine<K, R>,
    staged: &Engine<S, C>,
    max_bytes: usize,
    tag: Vec<u8>,
    check: Q,
) -> Result<(), SyncError<E>>
where
    K: Kernel,
    R: SyncRowCodec,
    S: Kernel,
    C: SyncRowCodec,
    Q: FnOnce() -> Result<(), String> + MaybeSend,
    E: MaybeSend,
{
    sync_stage(|| {
        publish_initial_history_with(
            engine,
            staged,
            max_bytes,
            engine::CommitOrigin::RemoteSync,
            Publication::Initial(Some(tag)),
            |transaction| async {
                check().map_err(SyncError::PreApply)?;
                transaction.commit().await.map_err(SyncError::Engine)
            },
        )
    })
    .await
}

/// Publishes staged local history if the destination revision still matches `expected`.
///
/// # Errors
///
/// Returns an error on revision mismatch, admission failure, or storage failure.
pub async fn publish_local_history_for<K, R, S, C, Q>(
    engine: &Engine<K, R>,
    staged: &Engine<S, C>,
    max_bytes: usize,
    expected: HistoryRevision,
    candidate: HistoryRevision,
    tag: Option<Vec<u8>>,
    origin: engine::CommitOrigin,
    check: Q,
) -> Result<(), SyncError<Infallible>>
where
    K: Kernel,
    R: SyncRowCodec,
    S: Kernel,
    C: SyncRowCodec,
    Q: FnOnce() -> Result<(), String> + MaybeSend,
{
    sync_stage(|| {
        publish_initial_history_with(
            engine,
            staged,
            max_bytes,
            origin,
            Publication::Local {
                expected,
                candidate,
                tag,
            },
            |transaction| async {
                check().map_err(SyncError::PreApply)?;
                transaction.commit().await.map_err(SyncError::Engine)
            },
        )
    })
    .await
}

enum Publication {
    Initial(Option<Vec<u8>>),
    Compare(HistoryPublication),
    Local {
        expected: HistoryRevision,
        candidate: HistoryRevision,
        tag: Option<Vec<u8>>,
    },
}

impl Publication {
    const fn revisions(&self) -> Option<(HistoryRevision, HistoryRevision)> {
        match self {
            Self::Initial(_) => None,
            Self::Compare(spec) => Some((spec.expected, spec.candidate)),
            Self::Local {
                expected,
                candidate,
                ..
            } => Some((*expected, *candidate)),
        }
    }
}

/// Publication receipts retained by one database. The oldest operations are evicted first.
pub const MAX_PUBLICATION_RECEIPTS: usize = 1024;

/// Writes one terminal receipt and evicts the oldest ones beyond the retention window.
/// Operation IDs are `UUIDv7`, so key order is age order.
async fn put_receipt<T: WriteTransaction>(
    transaction: &mut T,
    operation: Uuid,
    bytes: Vec<u8>,
) -> Result<(), EngineError> {
    transaction
        .ensure_table(ENGINE_PUBLISH_RECEIPTS_STORAGE)
        .await?;
    transaction
        .put_bytes(
            ENGINE_PUBLISH_RECEIPTS_STORAGE,
            operation.as_bytes().to_vec(),
            bytes,
        )
        .await?;
    let mut keys = Vec::new();
    {
        let receipts = transaction.scan_bytes(ENGINE_PUBLISH_RECEIPTS_STORAGE);
        pin_mut!(receipts);
        while let Some(entry) = receipts.next().await {
            keys.push(entry?.0);
        }
    }
    let excess = keys.len().saturating_sub(MAX_PUBLICATION_RECEIPTS);
    keys.sort_unstable();
    for key in keys
        .into_iter()
        .filter(|key| key != operation.as_bytes())
        .take(excess)
    {
        transaction
            .remove_bytes(ENGINE_PUBLISH_RECEIPTS_STORAGE, &key)
            .await?;
    }
    Ok(())
}

fn receipt_bytes(publication: HistoryPublication) -> Vec<u8> {
    [publication.expected, publication.candidate].concat()
}

fn cancelled_receipt_bytes(publication: HistoryPublication) -> Vec<u8> {
    let mut bytes = receipt_bytes(publication);
    bytes.push(0);
    bytes
}

fn publication_status(bytes: &[u8], publication: HistoryPublication) -> Option<bool> {
    if bytes == receipt_bytes(publication) {
        Some(true)
    } else if bytes == cancelled_receipt_bytes(publication) {
        Some(false)
    } else {
        None
    }
}

/// Checks whether a durable publication receipt exists for `publication`.
///
/// # Errors
///
/// Returns an error if the operation ID was reused with different revisions or storage fails.
pub async fn check_history_publication_for<K, R, E>(
    engine: &Engine<K, R>,
    publication: HistoryPublication,
) -> Result<bool, SyncError<E>>
where
    K: Kernel,
    R: SyncRowCodec,
{
    let receipt = engine
        .read_transaction(|_, transaction| {
            Box::pin(async move {
                transaction
                    .get_bytes(
                        ENGINE_PUBLISH_RECEIPTS_STORAGE,
                        publication.operation.as_bytes(),
                    )
                    .await
            })
        })
        .await?;
    receipt.map_or(Ok(false), |bytes| {
        publication_status(&bytes, publication).ok_or(SyncError::PublicationAlreadyUsed)
    })
}

/// Resolves a publication receipt, permanently cancelling it if uncommitted.
///
/// # Errors
///
/// Returns an error on conflicting operation reuse, admission failure, or storage failure.
pub async fn resolve_history_publication_for<K, R, Q, U, E>(
    engine: &Engine<K, R>,
    publication: HistoryPublication,
    check: Q,
) -> Result<bool, SyncError<E>>
where
    K: Kernel,
    R: SyncRowCodec,
    Q: FnOnce() -> U + MaybeSend,
    U: Future<Output = Result<(), String>> + MaybeSend,
    E: MaybeSend,
{
    engine
        .mutate_tables_with_commit(
            &[],
            move |_, transaction| {
                Box::pin(async move {
                    transaction.set_commit_origin(engine::CommitOrigin::LocalMetadata);
                    let key = publication.operation.as_bytes();
                    let (published, bytes) = match transaction
                        .get_bytes(ENGINE_PUBLISH_RECEIPTS_STORAGE, key)
                        .await?
                    {
                        Some(bytes) => (
                            publication_status(&bytes, publication).ok_or(
                                EngineError::InvalidQuery("publication operation already used"),
                            )?,
                            bytes,
                        ),
                        None => (false, cancelled_receipt_bytes(publication)),
                    };
                    put_receipt(transaction, publication.operation, bytes).await?;
                    Ok((published, MutationSummary::default()))
                })
            },
            |_| Ok(()),
            |transaction| {
                transaction.commit_checked(|| async { check().await.map_err(SyncError::PreApply) })
            },
        )
        .await
        .map_err(|error| match error {
            SyncError::Engine(EngineError::InvalidQuery("publication operation already used")) => {
                SyncError::PublicationAlreadyUsed
            }
            error => error,
        })
}

/// Publishes staged history using compare-and-swap semantics with a durable receipt.
///
/// # Errors
///
/// Returns an error on revision mismatch, reused operation ID, admission failure, or storage failure.
pub async fn compare_publish_history_for<K, R, S, C, Q, U, E>(
    engine: &Engine<K, R>,
    staged: &Engine<S, C>,
    max_bytes: usize,
    publication: HistoryPublication,
    origin: engine::CommitOrigin,
    check: Q,
) -> Result<(), SyncError<E>>
where
    K: Kernel,
    R: SyncRowCodec,
    S: Kernel,
    C: SyncRowCodec,
    Q: FnOnce() -> U + MaybeSend,
    U: Future<Output = Result<(), String>> + MaybeSend,
    E: MaybeSend,
{
    sync_stage(|| {
        publish_initial_history_with(
            engine,
            staged,
            max_bytes,
            origin,
            Publication::Compare(publication),
            |transaction| {
                transaction.commit_checked(|| async { check().await.map_err(SyncError::PreApply) })
            },
        )
    })
    .await
}

#[allow(
    clippy::too_many_lines,
    reason = "transactional publication verifies revisions and applies atomically"
)]
async fn publish_initial_history_with<K, R, S, C, Q, U, E>(
    engine: &Engine<K, R>,
    staged: &Engine<S, C>,
    max_bytes: usize,
    origin: engine::CommitOrigin,
    publication: Publication,
    commit: Q,
) -> Result<(), SyncError<E>>
where
    K: Kernel,
    R: SyncRowCodec,
    S: Kernel,
    C: SyncRowCodec,
    Q: FnOnce(K::WriteTransaction) -> U + MaybeSend,
    U: Future<Output = Result<(), SyncError<E>>> + MaybeSend,
    E: MaybeSend,
{
    let revisions = publication.revisions();
    // A compare or local stage is a delta over the destination. Unchanged rows have equal
    // summaries, so only the delta loads documents.
    let (units, current_keys) = if let Some((expected, candidate)) = revisions {
        let mut merged = sync_manifest_via_digests(engine)
            .await?
            .into_iter()
            .collect::<BTreeMap<_, _>>();
        // A changed destination is reported by the transaction, after its receipt check.
        let unchanged =
            history_revision_from_digests(merged.iter().map(|(key, digest)| (key, *digest)))
                == expected;
        let mut current_keys = BTreeSet::new();
        let mut changed = Vec::new();
        for (key, digest) in sync_manifest_via_digests(staged).await? {
            match merged.insert(key.clone(), digest) {
                Some(current) if current == digest => continue,
                Some(_) => {
                    current_keys.insert(key.clone());
                }
                None => {}
            }
            changed.push(key);
        }
        if unchanged
            && history_revision_from_digests(merged.iter().map(|(key, digest)| (key, *digest)))
                != candidate
        {
            return Err(EngineError::InvalidQuery("invalid publication candidate revision").into());
        }
        let units = staged
            .read_transaction(|codec, transaction| {
                sync_stage(|| export_units(codec, transaction, changed, max_bytes))
            })
            .await?;
        (units, current_keys)
    } else {
        let units = sync_stage(|| export_sync_state_bounded_for(staged, max_bytes)).await?;
        if units.is_empty() {
            return Err(EngineError::InvalidQuery("empty initial history").into());
        }
        (units, BTreeSet::new())
    };
    validate_state_batch_nonempty(&units)?;
    validate_row_addresses(&units, &[])?;
    let tables = units
        .iter()
        .map(|unit| {
            let SyncKey::Row { table, .. } = &unit.key;
            table.clone()
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    engine
        .mutate_tables_with_commit(
            &tables,
            move |codec, transaction| {
                Box::pin(async move {
                    transaction.set_commit_origin(origin);
                    let mut mutations = MutationSummary::default();
                    match &publication {
                        Publication::Initial(_) => {
                            if !catalog_history_is_empty(codec, transaction).await? {
                                return Err(EngineError::InvalidQuery("destination has history"));
                            }
                        }
                        Publication::Compare(spec) => {
                            if transaction
                                .get_bytes(
                                    ENGINE_PUBLISH_RECEIPTS_STORAGE,
                                    spec.operation.as_bytes(),
                                )
                                .await?
                                .is_some()
                            {
                                return Err(EngineError::InvalidQuery(
                                    "publication operation already used",
                                ));
                            }
                        }
                        Publication::Local { tag, .. } => {
                            if tag.is_some()
                                && transaction
                                    .get_bytes(ENGINE_INITIAL_RESTORE_STORAGE, &[])
                                    .await?
                                    .is_some()
                            {
                                return Err(EngineError::InvalidQuery(
                                    "local replica tag already exists",
                                ));
                            }
                        }
                    }
                    if let Some((expected, _)) = revisions {
                        if history_revision_in_tx(codec, transaction).await? != expected {
                            return Err(EngineError::InvalidQuery("destination history changed"));
                        }
                        for unit in units.iter().filter(|unit| current_keys.contains(&unit.key)) {
                            let SyncKey::Row { table, row } = &unit.key;
                            let state = codec
                                .export_state(transaction, table, *row, usize::MAX)
                                .await?
                                .unwrap_or_default();
                            let metadata = codec.export_metadata(transaction, table, *row).await?;
                            if codec
                                .snapshot_extends(
                                    transaction,
                                    table,
                                    *row,
                                    &state,
                                    &metadata,
                                    &unit.state,
                                    &unit.metadata,
                                )
                                .await?
                                == Some(false)
                            {
                                return Err(EngineError::InvalidQuery(
                                    "candidate does not extend destination history",
                                ));
                            }
                        }
                    }
                    for order in 0..=4 {
                        for unit in &units {
                            let SyncKey::Row { table, .. } = &unit.key;
                            if catalog_order(table) == order {
                                let mutation = merge_snapshot(codec, transaction, unit).await?;
                                if order < 4 {
                                    mutations.record_table(table);
                                } else {
                                    mutations.record_row(mutation);
                                }
                            }
                        }
                        if order == 3 {
                            validate_catalog(codec, transaction, &units, &[], None).await?;
                        }
                    }
                    if let Some((_, candidate)) = revisions
                        && history_revision_in_tx(codec, transaction).await? != candidate
                    {
                        return Err(EngineError::InvalidQuery(
                            "candidate does not extend destination history",
                        ));
                    }
                    match publication {
                        Publication::Initial(Some(tag))
                        | Publication::Local { tag: Some(tag), .. } => {
                            transaction
                                .ensure_table(ENGINE_INITIAL_RESTORE_STORAGE)
                                .await?;
                            transaction
                                .put_bytes(ENGINE_INITIAL_RESTORE_STORAGE, Vec::new(), tag)
                                .await?;
                        }
                        Publication::Initial(None) | Publication::Local { tag: None, .. } => {}
                        Publication::Compare(spec) => {
                            put_receipt(transaction, spec.operation, receipt_bytes(spec)).await?;
                        }
                    }
                    Ok(((), mutations))
                })
            },
            |()| Ok(()),
            commit,
        )
        .await
        .map_err(|error| match error {
            SyncError::Engine(EngineError::InvalidQuery("destination has history")) => {
                SyncError::DestinationHasHistory
            }
            SyncError::Engine(EngineError::InvalidQuery("destination history changed")) => {
                SyncError::DestinationChanged
            }
            SyncError::Engine(EngineError::InvalidQuery("publication operation already used")) => {
                SyncError::PublicationAlreadyUsed
            }
            error => error,
        })
}

/// Exports all persisted sync state units.
///
/// # Errors
///
/// Returns an error on storage or codec failure.
pub async fn export_sync_state_for<K, R>(
    engine: &Engine<K, R>,
) -> Result<Vec<SyncStateUnit>, EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    export_sync_state_bounded_for(engine, usize::MAX).await
}

/// Exports all persisted sync state units up to `max_bytes`.
///
/// # Errors
///
/// Returns an error if payload exceeds `max_bytes` or storage fails.
pub async fn export_sync_state_bounded_for<K, R>(
    engine: &Engine<K, R>,
    max_bytes: usize,
) -> Result<Vec<SyncStateUnit>, EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    engine
        .read_transaction(|codec, transaction| {
            sync_stage(|| export_transaction_history(codec, transaction, max_bytes))
        })
        .await
}

/// Exports the named rows that exist, in key order, up to `max_bytes`.
///
/// # Errors
///
/// Returns an error if payload exceeds `max_bytes` or storage fails.
pub async fn export_sync_state_keys_for<K, R>(
    engine: &Engine<K, R>,
    keys: Vec<SyncKey>,
    max_bytes: usize,
) -> Result<Vec<SyncStateUnit>, EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    engine
        .read_transaction(|codec, transaction| {
            sync_stage(|| export_units(codec, transaction, keys, max_bytes))
        })
        .await
}

async fn export_transaction_history<T, R>(
    codec: &R,
    transaction: &T,
    max_bytes: usize,
) -> Result<Vec<SyncStateUnit>, EngineError>
where
    T: ReadTransaction,
    R: SyncRowCodec,
{
    let mut tables = CATALOG_TABLES
        .iter()
        .map(|t| String::from(*t))
        .collect::<Vec<_>>();
    tables.extend(active_table_names(transaction, codec).await?);
    tables.sort_unstable();
    tables.dedup();
    let mut keys = Vec::new();
    for table in tables {
        let rows = codec.row_ids(transaction, &table);
        pin_mut!(rows);
        while let Some(row) = rows.next().await {
            keys.push(SyncKey::Row {
                table: table.clone(),
                row: row?,
            });
        }
    }
    export_units(codec, transaction, keys, max_bytes).await
}

async fn export_units<T, R>(
    codec: &R,
    transaction: &T,
    keys: Vec<SyncKey>,
    max_bytes: usize,
) -> Result<Vec<SyncStateUnit>, EngineError>
where
    T: ReadTransaction,
    R: SyncRowCodec,
{
    let mut used_bytes = 0usize;
    let mut units = Vec::new();
    for key in keys {
        let SyncKey::Row { table, row } = &key;
        let state_budget = max_bytes
            .saturating_sub(used_bytes)
            .saturating_sub(table.len())
            .saturating_sub(row.as_bytes().len())
            .saturating_sub(64);
        let state = codec
            .export_state(transaction, table, *row, state_budget)
            .await?
            .unwrap_or_default();
        let metadata = codec.export_metadata(transaction, table, *row).await?;
        if !state.is_empty() || !metadata.is_empty() {
            let state_bytes = state
                .len()
                .saturating_add(metadata.len())
                .saturating_add(table.len())
                .saturating_add(row.as_bytes().len())
                .saturating_add(64);
            used_bytes = account_engine_payload(used_bytes, state_bytes, max_bytes)?;
            units.push(SyncStateUnit::from_codec(codec, key, state, metadata)?);
        }
    }
    units.sort_unstable_by(|left, right| left.key.cmp(&right.key));
    Ok(units)
}

/// Applies one sync state unit.
///
/// # Errors
///
/// Returns an error on validation or storage failure.
pub async fn apply_sync_state_for<K, R>(
    engine: &Engine<K, R>,
    unit: SyncStateUnit,
) -> Result<(), EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    apply_sync_state_batch_for(engine, alloc::vec![unit]).await
}

/// Applies a batch of sync state units.
///
/// # Errors
///
/// Returns an error on validation or storage failure.
pub async fn apply_sync_state_batch_for<K, R>(
    engine: &Engine<K, R>,
    batch: Vec<SyncStateUnit>,
) -> Result<(), EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    let max_row_bytes = engine
        .row_write_limits()
        .max_row_history_bytes
        .max(MAX_APPLY_BATCH_BYTES);
    apply_received_batch(
        engine,
        Arc::new(batch),
        Arc::new(Vec::new()),
        None,
        false,
        None,
        max_row_bytes,
        &mut || Box::pin(ready(Ok(()))),
    )
    .await
    .map_err(ApplyError::into_engine)
}

/// Applies a batch of incremental sync changes.
///
/// # Errors
///
/// Returns an error on validation or storage failure.
pub async fn apply_incremental_changes_for<K, R>(
    engine: &Engine<K, R>,
    batch: &[SyncIncrementalChange],
) -> Result<(), EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    let max_row_bytes = engine
        .row_write_limits()
        .max_row_history_bytes
        .max(MAX_APPLY_BATCH_BYTES);
    apply_received_batch(
        engine,
        Arc::new(Vec::new()),
        Arc::new(batch.to_vec()),
        None,
        false,
        None,
        max_row_bytes,
        &mut || Box::pin(ready(Ok(()))),
    )
    .await
    .map_err(ApplyError::into_engine)
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "received batches share validation, application, and batching"
)]
async fn apply_received_batch<K, R>(
    engine: &Engine<K, R>,
    snapshots: Arc<Vec<SyncStateUnit>>,
    changes: Arc<Vec<SyncIncrementalChange>>,
    manifest: Option<&SyncManifest>,
    catalog_already_validated: bool,
    scope: Option<&TableScope<'_>>,
    max_row_history_bytes: usize,
    check: &mut Check<'_>,
) -> Result<(), ApplyError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    validate_state_batch_nonempty(&snapshots)?;
    validate_change_batch(&changes)?;
    validate_row_addresses(&snapshots, &changes)?;
    let has_catalog = snapshots.iter().any(|unit| {
        let SyncKey::Row { table, .. } = &unit.key;
        catalog_order(table) < 4
    }) || changes
        .iter()
        .any(|change| catalog_order(&change.table) < 4);
    let has_data = snapshots.iter().any(|unit| {
        let SyncKey::Row { table, .. } = &unit.key;
        catalog_order(table) == 4
    }) || changes
        .iter()
        .any(|change| catalog_order(&change.table) == 4);
    let expected = manifest.cloned();

    if has_catalog || (!catalog_already_validated && (manifest.is_some() || has_data)) {
        let mut tables = BTreeSet::new();
        for unit in snapshots.iter() {
            let SyncKey::Row { table, .. } = &unit.key;
            if catalog_order(table) < 4 {
                tables.insert(table.clone());
            }
        }
        for change in changes.iter() {
            if catalog_order(&change.table) < 4 {
                tables.insert(change.table.clone());
            }
        }
        let tables = tables.into_iter().collect::<Vec<_>>();
        let expected = expected.clone();
        let batch_snapshots = Arc::clone(&snapshots);
        let batch_changes = Arc::clone(&changes);
        check_apply(check).await?;
        engine
            .mutate_tables_with_commit(
                tables.as_slice(),
                move |codec, transaction| {
                    let snapshots = batch_snapshots;
                    let changes = batch_changes;
                    Box::pin(async move {
                        validate_state_batch(codec, &snapshots)?;
                        let mut mutations = MutationSummary::default();
                        for order in 0..4 {
                            for unit in snapshots.iter() {
                                let SyncKey::Row { table, .. } = &unit.key;
                                if catalog_order(table) == order {
                                    merge_snapshot(codec, transaction, unit).await?;
                                    mutations.record_table(table);
                                }
                            }
                        }
                        for order in 0..4 {
                            let mut grouped =
                                BTreeMap::<(String, Uuid), Vec<&SyncIncrementalChange>>::new();
                            for change in changes.iter() {
                                if catalog_order(&change.table) == order {
                                    grouped
                                        .entry((change.table.clone(), change.row))
                                        .or_default()
                                        .push(change);
                                }
                            }
                            for ((table, row), row_changes) in grouped {
                                merge_changes(codec, transaction, &table, row, &row_changes)
                                    .await?;
                                mutations.record_table(&table);
                            }
                        }
                        validate_catalog(
                            codec,
                            transaction,
                            snapshots.as_slice(),
                            changes.as_slice(),
                            expected.as_ref(),
                        )
                        .await?;
                        Ok(((), mutations))
                    })
                },
                |()| Ok(()),
                |transaction| commit_apply(transaction, check),
            )
            .await?;
    }

    if has_data {
        let mut rows = BTreeMap::<(String, Uuid), (Vec<usize>, Vec<usize>, usize)>::new();
        for (index, unit) in snapshots.iter().enumerate() {
            let SyncKey::Row { table, row } = &unit.key;
            if catalog_order(table) == 4 {
                let entry = rows.entry((table.clone(), *row)).or_default();
                entry.0.push(index);
                entry.2 = entry.2.saturating_add(sync_state_unit_estimate(unit));
            }
        }
        for (index, change) in changes.iter().enumerate() {
            if catalog_order(&change.table) == 4 {
                let entry = rows.entry((change.table.clone(), change.row)).or_default();
                entry.1.push(index);
                entry.2 = entry
                    .2
                    .saturating_add(sync_incremental_change_estimate(change));
            }
        }
        let mut batch = Vec::new();
        let mut batch_bytes = 0usize;
        let single_row_cap = max_row_history_bytes.max(MAX_APPLY_BATCH_BYTES);
        for ((table, _), (snapshot_indices, change_indices, bytes)) in rows {
            if bytes > single_row_cap {
                return Err(EngineError::LimitExceeded.into());
            }
            if !batch.is_empty() && batch_bytes.saturating_add(bytes) > MAX_APPLY_BATCH_BYTES {
                Box::pin(apply_data_row_batch(
                    engine,
                    Arc::clone(&snapshots),
                    Arc::clone(&changes),
                    take(&mut batch),
                    scope,
                    check,
                ))
                .await?;
                batch_bytes = 0;
            }
            batch_bytes = batch_bytes.saturating_add(bytes);
            batch.push((table, snapshot_indices, change_indices));
        }
        if !batch.is_empty() {
            Box::pin(apply_data_row_batch(
                engine, snapshots, changes, batch, scope, check,
            ))
            .await?;
        }
    }

    Ok(())
}

async fn apply_data_row_batch<K, R>(
    engine: &Engine<K, R>,
    snapshots: Arc<Vec<SyncStateUnit>>,
    changes: Arc<Vec<SyncIncrementalChange>>,
    rows: Vec<(String, Vec<usize>, Vec<usize>)>,
    scope: Option<&TableScope<'_>>,
    check: &mut Check<'_>,
) -> Result<(), ApplyError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    let mut tables = BTreeSet::new();
    for (table, _, _) in &rows {
        tables.insert(table.clone());
    }
    let tables = tables.into_iter().collect::<Vec<_>>();
    check_apply(check).await?;
    let candidate_tables = scope.and_then(TableScope::candidate_tables);
    engine
        .mutate_tables_with_commit(
            tables.as_slice(),
            move |codec, transaction| {
                Box::pin(async move {
                    validate_state_batch(codec, &snapshots)?;
                    let mut mutations = MutationSummary::default();
                    let mut candidates = Vec::new();
                    for (table, snapshot_indices, change_indices) in rows {
                        for index in &snapshot_indices {
                            candidates.push(snapshots[*index].key.clone());
                        }
                        for index in &change_indices {
                            candidates.push(SyncKey::Row {
                                table: table.clone(),
                                row: changes[*index].row,
                            });
                        }
                        for index in snapshot_indices {
                            let mutation =
                                merge_snapshot(codec, transaction, &snapshots[index]).await?;
                            mutations.record_row(mutation);
                        }
                        let mut grouped = BTreeMap::<Uuid, Vec<&SyncIncrementalChange>>::new();
                        for index in change_indices {
                            let change = &changes[index];
                            grouped.entry(change.row).or_default().push(change);
                        }
                        for (row, row_changes) in grouped {
                            let mutation =
                                merge_changes(codec, transaction, &table, row, &row_changes)
                                    .await?;
                            mutations.record_row(mutation);
                        }
                    }
                    let view = read_candidate_view(
                        codec,
                        transaction,
                        candidates,
                        SyncValidationDirection::Incoming,
                        candidate_tables,
                    )
                    .await?;
                    Ok((view, mutations))
                })
            },
            |view| {
                if let Some(scope) = scope {
                    scope.validate_candidates(view.as_ref())?;
                }
                Ok(())
            },
            |transaction| commit_apply(transaction, check),
        )
        .await
        .map(|_| ())
}

#[allow(
    clippy::too_many_lines,
    reason = "drains and validates staged catalog snapshots and changes in apply order"
)]
async fn apply_catalog_lazy_stages<K, R, S>(
    engine: &Engine<K, R>,
    stages: Vec<S>,
    scope: Option<&mut TableScope<'_>>,
    check: &mut Check<'_>,
) -> Result<(), ApplyError>
where
    K: Kernel,
    R: SyncRowCodec,
    S: SyncStage,
{
    let mut catalog_snapshots = Vec::new();
    let mut catalog_changes = Vec::new();
    for (slot_idx, mut stage) in stages.into_iter().enumerate() {
        while let Some(record) = stage
            .next_record()
            .await
            .map_err(|error| EngineError::custom(error.to_string()))?
        {
            let decoded_record: StagedRecord = postcard::from_bytes(&record)
                .map_err(|error| EngineError::custom(error.to_string()))?;
            let expected_order = u8::try_from(slot_idx % 4).expect("four catalog stages");
            match decoded_record {
                StagedRecord::State(unit) => {
                    validate_row_addresses(from_ref(&unit), &[])?;
                    let SyncKey::Row { table, .. } = &unit.key;
                    if catalog_order(table) != expected_order {
                        return Err(EngineError::custom(
                            "Staged catalog state has an invalid apply order",
                        )
                        .into());
                    }
                    catalog_snapshots.push(unit);
                }
                StagedRecord::Changes(changes) => {
                    validate_row_addresses(&[], &changes)?;
                    for change in &changes {
                        if catalog_order(&change.table) != expected_order {
                            return Err(EngineError::custom(
                                "Staged catalog change has an invalid apply order",
                            )
                            .into());
                        }
                    }
                    catalog_changes.extend(changes);
                }
            }
        }
    }
    if let Some(scope) = scope {
        for order in 0..4 {
            for unit in &catalog_snapshots {
                let SyncKey::Row { table, .. } = &unit.key;
                if catalog_order(table) == order {
                    scope.validate(engine, unit).await?;
                }
            }
        }
        for order in 0..4 {
            let changes = catalog_changes
                .iter()
                .filter(|change| catalog_order(&change.table) == order);
            validate_change_chains(engine, &mut *scope, changes).await?;
        }
    }
    let tables = CATALOG_TABLES
        .iter()
        .map(|t| String::from(*t))
        .collect::<Vec<_>>();
    check_apply(check).await?;
    sync_stage(|| {
        engine.mutate_tables_with_commit(
            &tables,
            move |codec, transaction| {
                sync_stage(|| async move {
                    let mut mutations = MutationSummary::default();
                    validate_state_batch(codec, &catalog_snapshots)?;
                    for order in 0..4 {
                        for unit in &catalog_snapshots {
                            let SyncKey::Row { table, .. } = &unit.key;
                            if catalog_order(table) == order {
                                merge_snapshot(codec, transaction, unit).await?;
                                mutations.record_table(table);
                            }
                        }
                    }
                    for order in 0..4 {
                        let mut grouped =
                            BTreeMap::<(String, Uuid), Vec<&SyncIncrementalChange>>::new();
                        for change in &catalog_changes {
                            if catalog_order(&change.table) == order {
                                grouped
                                    .entry((change.table.clone(), change.row))
                                    .or_default()
                                    .push(change);
                            }
                        }
                        for ((table, row), row_changes) in grouped {
                            merge_changes(codec, transaction, &table, row, &row_changes).await?;
                            mutations.record_table(&table);
                        }
                    }
                    sync_stage(|| {
                        validate_catalog(
                            codec,
                            transaction,
                            &catalog_snapshots,
                            &catalog_changes,
                            None,
                        )
                    })
                    .await?;
                    Ok(((), mutations))
                })
            },
            |()| Ok(()),
            |transaction| commit_apply(transaction, check),
        )
    })
    .await
}

struct StagedDataApply {
    snapshots: usize,
    changes: usize,
    requests: Vec<(String, Uuid)>,
}

type ExpectedRecovery<'a> = (
    &'a BTreeSet<(String, Uuid)>,
    &'a mut BTreeSet<(String, Uuid)>,
);

#[allow(
    clippy::too_many_lines,
    reason = "applies staged snapshots and changes in bounded atomic batches"
)]
async fn apply_staged_data<K, R, S>(
    engine: &Engine<K, R>,
    stage: &mut S,
    snapshots: bool,
    scope: Option<&TableScope<'_>>,
    mut expected_recovery: Option<ExpectedRecovery<'_>>,
    max_row_history_bytes: usize,
    check: &mut Check<'_>,
) -> Result<StagedDataApply, ApplyError>
where
    K: Kernel,
    R: SyncRowCodec,
    S: SyncStage,
{
    let mut applied = StagedDataApply {
        snapshots: 0,
        changes: 0,
        requests: Vec::new(),
    };
    let mut pending_snapshots = Vec::new();
    let mut pending_snapshot_bytes = 0usize;
    let mut pending_changes = Vec::new();
    let mut pending_change_bytes = 0usize;
    let single_row_cap = max_row_history_bytes.max(MAX_APPLY_BATCH_BYTES);

    while let Some(record) = stage
        .next_record()
        .await
        .map_err(|error| EngineError::custom(error.to_string()))?
    {
        let staged: StagedRecord = postcard::from_bytes(&record)
            .map_err(|error| EngineError::custom(error.to_string()))?;
        match (snapshots, staged) {
            (true, StagedRecord::State(unit)) => {
                let bytes = sync_state_unit_estimate(&unit);
                if bytes > single_row_cap {
                    return Err(EngineError::LimitExceeded.into());
                }
                if !pending_snapshots.is_empty()
                    && pending_snapshot_bytes.saturating_add(bytes) > MAX_APPLY_BATCH_BYTES
                {
                    let recovery_arg = expected_recovery
                        .as_mut()
                        .map(|(expected, seen)| (*expected, &mut **seen));
                    let completed = apply_staged_snapshot_batch(
                        engine,
                        take(&mut pending_snapshots),
                        scope,
                        recovery_arg,
                        max_row_history_bytes,
                        check,
                    )
                    .await?;
                    merge_staged_apply(&mut applied, completed);
                    pending_snapshot_bytes = 0;
                }
                pending_snapshot_bytes = pending_snapshot_bytes.saturating_add(bytes);
                pending_snapshots.push(unit);
            }
            (false, StagedRecord::Changes(changes)) => {
                let Some(first) = changes.first() else {
                    continue;
                };
                if changes
                    .iter()
                    .any(|change| change.table != first.table || change.row != first.row)
                {
                    return Err(EngineError::custom(
                        "Change record in data stage spans multiple rows",
                    )
                    .into());
                }
                let bytes = changes.iter().fold(0usize, |total, change| {
                    total.saturating_add(sync_incremental_change_estimate(change))
                });
                if bytes > single_row_cap {
                    return Err(EngineError::LimitExceeded.into());
                }
                if !pending_changes.is_empty()
                    && pending_change_bytes.saturating_add(bytes) > MAX_APPLY_BATCH_BYTES
                {
                    let completed = apply_staged_change_batch(
                        engine,
                        take(&mut pending_changes),
                        scope,
                        max_row_history_bytes,
                        check,
                    )
                    .await?;
                    merge_staged_apply(&mut applied, completed);
                    pending_change_bytes = 0;
                }
                pending_change_bytes = pending_change_bytes.saturating_add(bytes);
                pending_changes.extend(changes);
            }
            _ => return Err(EngineError::custom("Unexpected record in data stage").into()),
        }
    }
    if !pending_snapshots.is_empty() {
        let recovery_arg = expected_recovery
            .as_mut()
            .map(|(expected, seen)| (*expected, &mut **seen));
        let completed = apply_staged_snapshot_batch(
            engine,
            take(&mut pending_snapshots),
            scope,
            recovery_arg,
            max_row_history_bytes,
            check,
        )
        .await?;
        merge_staged_apply(&mut applied, completed);
    }
    if !pending_changes.is_empty() {
        let completed = apply_staged_change_batch(
            engine,
            take(&mut pending_changes),
            scope,
            max_row_history_bytes,
            check,
        )
        .await?;
        merge_staged_apply(&mut applied, completed);
    }
    Ok(applied)
}

fn merge_staged_apply(target: &mut StagedDataApply, source: StagedDataApply) {
    target.snapshots = target.snapshots.saturating_add(source.snapshots);
    target.changes = target.changes.saturating_add(source.changes);
    for request in source.requests {
        if !target.requests.contains(&request) {
            target.requests.push(request);
        }
    }
}

async fn apply_staged_snapshot_batch<K, R>(
    engine: &Engine<K, R>,
    units: Vec<SyncStateUnit>,
    scope: Option<&TableScope<'_>>,
    expected_recovery: Option<ExpectedRecovery<'_>>,
    max_row_history_bytes: usize,
    check: &mut Check<'_>,
) -> Result<StagedDataApply, ApplyError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    if let Some(scope_ref) = scope {
        for unit in &units {
            let mut s = scope_ref.clone();
            s.validate(engine, unit).await?;
        }
    }
    if let Some((expected, seen)) = expected_recovery {
        for unit in &units {
            let SyncKey::Row { table, row } = &unit.key;
            let addr = (table.clone(), *row);
            if !expected.contains(&addr) || !seen.insert(addr) {
                return Err(ApplyError::Engine(EngineError::custom(
                    "unexpected or duplicate recovery snapshot",
                )));
            }
        }
    }
    let count = units.len();
    let units = Arc::new(units);
    match Box::pin(apply_received_batch(
        engine,
        Arc::clone(&units),
        Arc::new(Vec::new()),
        None,
        true,
        scope,
        max_row_history_bytes,
        check,
    ))
    .await
    {
        Ok(()) => Ok(StagedDataApply {
            snapshots: count,
            changes: 0,
            requests: Vec::new(),
        }),
        Err(ApplyError::Engine(EngineError::SyncDependencyUnavailable)) => {
            let units = Arc::try_unwrap(units).unwrap_or_else(|shared| shared.as_ref().clone());
            let mut applied = StagedDataApply {
                snapshots: 0,
                changes: 0,
                requests: Vec::new(),
            };
            for unit in units {
                let SyncKey::Row { table, row } = unit.key.clone();
                match Box::pin(apply_received_batch(
                    engine,
                    Arc::new(alloc::vec![unit]),
                    Arc::new(Vec::new()),
                    None,
                    true,
                    scope,
                    max_row_history_bytes,
                    check,
                ))
                .await
                {
                    Ok(()) => applied.snapshots += 1,
                    Err(ApplyError::Engine(EngineError::SyncDependencyUnavailable)) => {
                        applied.requests.push((table, row));
                    }
                    Err(error) => return Err(error),
                }
            }
            Ok(applied)
        }
        Err(error) => Err(error),
    }
}

async fn apply_staged_change_batch<K, R>(
    engine: &Engine<K, R>,
    changes: Vec<SyncIncrementalChange>,
    scope: Option<&TableScope<'_>>,
    max_row_history_bytes: usize,
    check: &mut Check<'_>,
) -> Result<StagedDataApply, ApplyError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    if let Some(scope_ref) = scope {
        validate_change_chains(engine, &mut scope_ref.clone(), &changes).await?;
    }
    let count = changes.len();
    let changes = Arc::new(changes);
    match Box::pin(apply_received_batch(
        engine,
        Arc::new(Vec::new()),
        Arc::clone(&changes),
        None,
        true,
        scope,
        max_row_history_bytes,
        check,
    ))
    .await
    {
        Ok(()) => Ok(StagedDataApply {
            snapshots: 0,
            changes: count,
            requests: Vec::new(),
        }),
        Err(ApplyError::Engine(EngineError::SyncDependencyUnavailable)) => {
            let changes = Arc::try_unwrap(changes).unwrap_or_else(|shared| shared.as_ref().clone());
            let mut rows = BTreeMap::<(String, Uuid), Vec<SyncIncrementalChange>>::new();
            for change in changes {
                rows.entry((change.table.clone(), change.row))
                    .or_default()
                    .push(change);
            }
            let mut applied = StagedDataApply {
                snapshots: 0,
                changes: 0,
                requests: Vec::new(),
            };
            for ((table, row), row_changes) in rows {
                let len = row_changes.len();
                match Box::pin(apply_received_batch(
                    engine,
                    Arc::new(Vec::new()),
                    Arc::new(row_changes),
                    None,
                    true,
                    scope,
                    max_row_history_bytes,
                    check,
                ))
                .await
                {
                    Ok(()) => applied.changes += len,
                    Err(ApplyError::Engine(EngineError::SyncDependencyUnavailable)) => {
                        applied.requests.push((table, row));
                    }
                    Err(error) => return Err(error),
                }
            }
            Ok(applied)
        }
        Err(error) => Err(error),
    }
}

/// Inspects each row's staged changes as one chain on top of the committed history.
async fn validate_change_chains<'a, K, R>(
    engine: &Engine<K, R>,
    mut scope: impl DerefMut<Target = TableScope<'a>>,
    changes: impl IntoIterator<Item = &SyncIncrementalChange>,
) -> Result<(), EngineError>
where
    K: Kernel,
    R: SyncRowCodec,
{
    let mut chains = BTreeMap::<(&str, Uuid), Vec<&[u8]>>::new();
    for change in changes {
        chains
            .entry((&change.table, change.row))
            .or_default()
            .push(&change.payload);
    }
    for ((table, row), chain) in chains {
        scope
            .validate_payload(engine, table, row, &chain, &[])
            .await?;
    }
    Ok(())
}

const fn sync_state_unit_estimate(unit: &SyncStateUnit) -> usize {
    let SyncKey::Row { table, .. } = &unit.key;
    size_of::<SyncStateUnit>()
        .saturating_add(table.len())
        .saturating_add(16)
        .saturating_add(unit.state.len())
        .saturating_add(unit.metadata.len())
}

const fn sync_incremental_change_estimate(change: &SyncIncrementalChange) -> usize {
    size_of::<SyncIncrementalChange>()
        .saturating_add(change.table.len())
        .saturating_add(16)
        .saturating_add(change.id.0.len())
        .saturating_add(change.payload.len())
}

async fn merge_snapshot<T, R>(
    codec: &R,
    transaction: &mut T,
    unit: &SyncStateUnit,
) -> Result<RowMutation, EngineError>
where
    T: WriteTransaction,
    R: SyncRowCodec,
{
    let SyncKey::Row { table, row } = &unit.key;
    let pre_old = if unit.metadata.is_empty() {
        None
    } else {
        let old = codec.get_row(transaction, table, row).await?;
        codec
            .merge_metadata(transaction, table, *row, &unit.metadata)
            .await?;
        old
    };
    let (state_old, new) = if unit.state.is_empty() {
        (None, None)
    } else {
        codec
            .merge_state(transaction, table, *row, &unit.state)
            .await?
    };
    if new.is_none() && !codec.row_is_deleted(transaction, table, row).await? {
        return Err(EngineError::custom(format!(
            "Sync state for {table} row {row} produced no row"
        )));
    }
    Ok(RowMutation {
        table: table.clone(),
        row: *row,
        old: pre_old.or(state_old),
        new,
    })
}

async fn merge_changes<T, R>(
    codec: &R,
    transaction: &mut T,
    table: &str,
    row: Uuid,
    changes: &[&SyncIncrementalChange],
) -> Result<RowMutation, EngineError>
where
    T: WriteTransaction,
    R: SyncRowCodec,
{
    let batch: Vec<_> = changes
        .iter()
        .map(|change| (change.id.clone(), change.payload.as_slice()))
        .collect();
    let (old, new) = codec.apply_changes(transaction, table, row, &batch).await?;
    Ok(RowMutation {
        table: String::from(table),
        row,
        old,
        new,
    })
}

#[allow(
    clippy::too_many_lines,
    reason = "catalog validation checks state, changes, and dependency order"
)]
async fn validate_catalog<T, R>(
    codec: &R,
    transaction: &T,
    snapshots: &[SyncStateUnit],
    changes: &[SyncIncrementalChange],
    manifest: Option<&SyncManifest>,
) -> Result<(), EngineError>
where
    T: ReadTransaction,
    R: SyncRowCodec,
{
    if snapshots.is_empty() && changes.is_empty() && manifest.is_none() {
        return Ok(());
    }
    let mut field_status: BTreeMap<Uuid, BTreeMap<String, bool>> = BTreeMap::new();
    let mut table_columns: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut index_columns: BTreeMap<Uuid, Vec<String>> = BTreeMap::new();
    let mut table_definitions = Vec::new();
    let mut index_definitions = Vec::new();
    let mut lookup_bytes = 0usize;
    for table in CATALOG_TABLES {
        let rows = codec.scan_row_states(transaction, table);
        pin_mut!(rows);
        while let Some(state) = rows.next().await {
            let (id, value, deleted) = state?;
            if deleted {
                continue;
            }
            let values = &value.values;
            let valid = match table {
                ENGINE_TABLES_STORAGE => values.len() == 1 && values[0].as_text().is_some(),
                ENGINE_TABLE_FIELDS_STORAGE => {
                    values.len() == 7
                        && values[0].to_uuid().is_some()
                        && values[1].as_text().is_some()
                        && values[2].as_text().is_some()
                        && values[3].to_type().is_some()
                        && values[5].to_integer().is_some_and(|position| position >= 0)
                        && values[6].to_bool().is_some()
                }
                ENGINE_INDICES_STORAGE => {
                    values.len() == 4
                        && values[0].as_text().is_some()
                        && values[1].as_text().is_some()
                        && values[2].to_bool().is_some()
                        && values[3].to_uuid().is_some()
                }
                ENGINE_INDEX_FIELDS_STORAGE => {
                    values.len() == 4
                        && values[0].to_uuid().is_some()
                        && values[1].to_integer().is_some_and(|position| position >= 0)
                        && values[2].as_text().is_some()
                        && values[3].to_uuid().is_some()
                }
                _ => false,
            };
            if !valid {
                return Err(EngineError::custom(format!(
                    "Invalid catalog row {id} in {table}"
                )));
            }
            match table {
                ENGINE_TABLES_STORAGE => {
                    let name = values[0].as_text().expect("validated");
                    table_definitions.push((id, name.to_string()));
                }
                ENGINE_TABLE_FIELDS_STORAGE => {
                    let table_id = values[0].to_uuid().expect("validated");
                    let name = values[1].as_text().expect("validated");
                    let column = values[2].as_text().expect("validated");
                    lookup_bytes = lookup_bytes
                        .saturating_add(name.len().saturating_mul(2))
                        .saturating_add(column.len())
                        .saturating_add(1024);
                    if lookup_bytes > MAX_CATALOG_LOOKUP_BYTES {
                        return Err(EngineError::custom("Catalog field lookup exceeds limit"));
                    }
                    let has_pk = field_status
                        .entry(table_id)
                        .or_default()
                        .entry(name.to_string())
                        .or_default();
                    if values[6].to_bool() == Some(true) {
                        if values[3].to_type() == Some(value::ValueType::Null) {
                            return Err(EngineError::custom(format!(
                                "Invalid catalog: table {name} has a null-type primary key"
                            )));
                        }
                        *has_pk = true;
                    }
                    table_columns
                        .entry(name.to_string())
                        .or_default()
                        .insert(column.to_string());
                }
                ENGINE_INDEX_FIELDS_STORAGE => {
                    let index_id = values[0].to_uuid().expect("validated");
                    let column = values[2].as_text().expect("validated");
                    lookup_bytes = lookup_bytes
                        .saturating_add(column.len())
                        .saturating_add(256);
                    if lookup_bytes > MAX_CATALOG_LOOKUP_BYTES {
                        return Err(EngineError::custom("Catalog field lookup exceeds limit"));
                    }
                    index_columns
                        .entry(index_id)
                        .or_default()
                        .push(column.to_string());
                }
                ENGINE_INDICES_STORAGE => {
                    let name = values[1].as_text().expect("validated");
                    let table_id = values[3].to_uuid().expect("validated");
                    index_definitions.push((id, name.to_string(), table_id));
                }
                _ => {}
            }
        }
    }
    let mut table_names = BTreeSet::new();
    for (table_id, name) in table_definitions {
        if matches!(
            name.as_str(),
            ENGINE_PUBLISH_RECEIPTS_STORAGE | ENGINE_INITIAL_RESTORE_STORAGE
        ) {
            return Err(EngineError::InvalidQuery("reserved local metadata storage"));
        }
        table_names.insert(name.clone());
        let Some(has_pk) = field_status
            .get(&table_id)
            .and_then(|names| names.get(&name))
        else {
            return Err(EngineError::custom(format!(
                "Incomplete catalog: table {name} has no fields"
            )));
        };
        if !has_pk {
            return Err(EngineError::custom(format!(
                "Incomplete catalog: table {name} has no primary key"
            )));
        }
    }
    for table in snapshots
        .iter()
        .map(|u| match &u.key {
            SyncKey::Row { table, .. } => table.as_str(),
        })
        .chain(changes.iter().map(|c| c.table.as_str()))
    {
        if catalog_order(table) == 4
            && !table_names.contains(table)
            && codec
                .table_drop_events(transaction, table)
                .await?
                .is_empty()
        {
            return Err(EngineError::custom(format!(
                "Incomplete catalog: data table {table} has no definition"
            )));
        }
    }
    for (id, name, table_id) in index_definitions {
        if codec
            .table_definition_was_dropped(transaction, &table_id)
            .await?
        {
            continue;
        }
        if !table_names.contains(&name) {
            return Err(EngineError::custom(format!(
                "Incomplete catalog: index {id} references missing table {name}"
            )));
        }
        let Some(columns) = index_columns.get(&id) else {
            return Err(EngineError::custom(format!(
                "Incomplete catalog: index {id} has no fields"
            )));
        };
        let available = table_columns.get(&name);
        for column in columns {
            if !available.is_some_and(|cols| cols.contains(column)) {
                return Err(EngineError::custom(format!(
                    "Incomplete catalog: index {id} references missing column {column}"
                )));
            }
        }
    }
    Ok(())
}

fn validate_row_addresses(
    snapshots: &[SyncStateUnit],
    changes: &[SyncIncrementalChange],
) -> Result<(), EngineError> {
    for unit in snapshots {
        let SyncKey::Row { table, row } = &unit.key;
        validate_history_row_address(table, row)?;
    }
    for change in changes {
        validate_history_row_address(&change.table, &change.row)?;
    }
    Ok(())
}

fn validate_history_row_address(table: &str, row: &Uuid) -> Result<(), EngineError> {
    if matches!(
        table,
        ENGINE_PUBLISH_RECEIPTS_STORAGE | ENGINE_INITIAL_RESTORE_STORAGE
    ) {
        return Err(EngineError::InvalidQuery("reserved local metadata storage"));
    }
    validate_row_id(table, row)
}

fn validate_state_batch_nonempty(batch: &[SyncStateUnit]) -> Result<(), EngineError> {
    if batch
        .iter()
        .any(|unit| unit.state.is_empty() && unit.metadata.is_empty())
    {
        return Err(EngineError::custom(
            "Invalid sync state: empty row state and metadata",
        ));
    }
    Ok(())
}

fn validate_state_batch<R: SyncRowCodec>(
    codec: &R,
    batch: &[SyncStateUnit],
) -> Result<(), EngineError> {
    validate_state_batch_nonempty(batch)?;
    for unit in batch {
        if !unit.verify_with_codec(codec)? {
            return Err(EngineError::custom("Invalid sync state digest"));
        }
    }
    Ok(())
}

fn validate_change_batch(batch: &[SyncIncrementalChange]) -> Result<(), EngineError> {
    for change in batch {
        if change.id.0.is_empty() || change.payload.is_empty() {
            return Err(EngineError::custom("Invalid incremental change frame"));
        }
    }
    Ok(())
}

fn account_engine_payload(used: usize, incoming: usize, max: usize) -> Result<usize, EngineError> {
    let size = used.saturating_add(incoming);
    if size > max {
        Err(EngineError::custom(format!(
            "sync session payload size {size} exceeds {max} bytes"
        )))
    } else {
        Ok(size)
    }
}

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod test_support;

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, string::String, vec, vec::Vec};
    use core::future::ready;

    use engine::{
        DocumentChangeId, DocumentDigest, Engine, EngineResult, InMemoryKernel, Kernel,
        ReadTransaction, RowCatalog, RowCodec, RowReconciler, RowSyncSummary, Uuid,
        WriteTransaction,
    };
    use futures::{
        SinkExt, Stream, StreamExt,
        channel::mpsc::{Receiver, Sender, UnboundedReceiver, UnboundedSender, channel, unbounded},
        executor::block_on,
        join,
        stream::empty as empty_stream,
    };
    use platform::BoxFuture;

    use super::{
        SessionConfig, SyncError, SyncHello, SyncMessage, SyncRole, SyncSelection, SyncTransport,
        exchange_hello, synchronize, synchronize_pull_pinned,
        synchronize_selected_with_stage_factory_checked,
    };
    use crate::{
        MemorySyncStageFactory, PROTOCOL_VERSION, SelectionMode, SyncReceiver, SyncSender,
        decode_frame, encode_frame,
    };

    #[derive(Default)]
    struct VecTransport {
        inbound: Vec<Vec<u8>>,
        outbound: Vec<Vec<u8>>,
    }

    impl SyncTransport for VecTransport {
        type Error = &'static str;

        fn receive(&mut self) -> impl Future<Output = Result<Vec<u8>, Self::Error>> + Send {
            ready(if self.inbound.is_empty() {
                Err("eof")
            } else {
                Ok(self.inbound.remove(0))
            })
        }

        fn send(&mut self, frame: Vec<u8>) -> impl Future<Output = Result<(), Self::Error>> + Send {
            self.outbound.push(frame);
            ready(Ok(()))
        }
    }

    #[test]
    fn rejects_v9_and_v11_protocol_versions() {
        block_on(async {
            for bad_version in [9u16, 11u16] {
                let bad = SyncMessage::Hello(SyncHello {
                    protocol_version: bad_version,
                    max_frame_bytes: 4096,
                    selection_mode: SelectionMode::All,
                    resumable: false,
                    cursor: None,
                    catalog_digest: DocumentDigest([0; 32]),
                });
                let mut tx = VecTransport {
                    inbound: vec![encode_frame(&bad).expect("encode bad hello")],
                    outbound: Vec::new(),
                };
                let local = SyncHello {
                    protocol_version: PROTOCOL_VERSION,
                    max_frame_bytes: 4096,
                    selection_mode: SelectionMode::All,
                    resumable: false,
                    cursor: None,
                    catalog_digest: DocumentDigest([0; 32]),
                };
                let mut budget = super::ReceiveBudget::new(&SessionConfig::default());
                let err = exchange_hello(&mut tx, SyncRole::Responder, &local, &mut budget)
                    .await
                    .expect_err("must reject legacy version");
                assert!(matches!(err, SyncError::IncompatibleProtocol(v) if v == bad_version));
                assert!(matches!(
                    decode_frame(tx.outbound.last().expect("abort sent")).expect("decode abort"),
                    SyncMessage::Abort(_)
                ));
            }
        });
    }

    #[test]
    fn empty_selection_finishes_with_zero_stage_creations_and_minimal_wire() {
        struct Chan {
            tx: UnboundedSender<Vec<u8>>,
            rx: UnboundedReceiver<Vec<u8>>,
            sent_bytes: usize,
        }
        impl SyncTransport for Chan {
            type Error = &'static str;
            async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
                self.rx.next().await.ok_or("eof")
            }
            fn send(
                &mut self,
                frame: Vec<u8>,
            ) -> impl Future<Output = Result<(), Self::Error>> + Send {
                self.sent_bytes += frame.len();
                ready(self.tx.unbounded_send(frame).map_err(|_error| "closed"))
            }
        }
        block_on(async {
            let left = Engine::new(InMemoryKernel::new(), super::test_support::TestCodec);
            let right = Engine::new(InMemoryKernel::new(), super::test_support::TestCodec);
            let (tx_lr, rx_lr) = unbounded();
            let (tx_rl, rx_rl) = unbounded();

            let mut ltx = Chan {
                tx: tx_lr,
                rx: rx_rl,
                sent_bytes: 0,
            };
            let mut rtx = Chan {
                tx: tx_rl,
                rx: rx_lr,
                sent_bytes: 0,
            };
            let lf = MemorySyncStageFactory::new(1024 * 1024);
            let rf = MemorySyncStageFactory::new(1024 * 1024);
            let cfg = SessionConfig::default();
            let empty = SyncSelection::Selected {
                tables: Vec::new(),
                rows: Vec::new(),
            };
            let (lres, rres) = futures::join!(
                synchronize_selected_with_stage_factory_checked(
                    &left,
                    &mut ltx,
                    &cfg,
                    SyncRole::Initiator,
                    &lf,
                    empty.clone(),
                    || ready(Ok(())),
                ),
                synchronize_selected_with_stage_factory_checked(
                    &right,
                    &mut rtx,
                    &cfg,
                    SyncRole::Responder,
                    &rf,
                    empty,
                    || ready(Ok(())),
                ),
            );
            let lres = lres.expect("left empty sync");
            let rres = rres.expect("right empty sync");
            assert!(lres.completed && rres.completed);
            assert_eq!(lf.created_count(), 0);
            assert_eq!(rf.created_count(), 0);
            assert!(ltx.sent_bytes < 100 && rtx.sent_bytes < 100);
        });
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "synthetic codec verifies v10 discovery avoids full change inventory"
    )]
    fn high_commit_count_discovery_stays_bounded() {
        struct CountingChan {
            tx: UnboundedSender<Vec<u8>>,
            rx: UnboundedReceiver<Vec<u8>>,
            sent_bytes: usize,
        }
        impl SyncTransport for CountingChan {
            type Error = &'static str;
            async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
                self.rx.next().await.ok_or("eof")
            }
            fn send(
                &mut self,
                frame: Vec<u8>,
            ) -> impl Future<Output = Result<(), Self::Error>> + Send {
                self.sent_bytes += frame.len();
                ready(self.tx.unbounded_send(frame).map_err(|_error| "closed"))
            }
        }
        struct SyntheticCodec;
        impl RowCodec for SyntheticCodec {
            fn ensure_table<T: WriteTransaction>(
                &self,
                _tx: &mut T,
                _t: &str,
            ) -> impl Future<Output = EngineResult<()>> + Send {
                ready(Ok(()))
            }
            fn drop_table<T: WriteTransaction>(
                &self,
                _tx: &mut T,
                _t: &str,
            ) -> impl Future<Output = EngineResult<()>> + Send {
                ready(Ok(()))
            }
            fn get_row<T: ReadTransaction>(
                &self,
                _tx: &T,
                _t: &str,
                _r: &Uuid,
            ) -> impl Future<Output = EngineResult<Option<value::Row>>> + Send {
                ready(Ok(None))
            }
            fn scan_rows<'a, T: ReadTransaction>(
                &'a self,
                _tx: &'a T,
                _t: &'a str,
                _c: Option<RowCatalog<'a>>,
            ) -> impl Stream<Item = EngineResult<(Uuid, value::Row)>> + Send + 'a {
                empty_stream()
            }
            fn put_row<T: WriteTransaction>(
                &self,
                _tx: &mut T,
                _t: &str,
                _r: Uuid,
                _v: value::Row,
            ) -> impl Future<Output = EngineResult<()>> + Send {
                ready(Ok(()))
            }
            fn remove_row<T: WriteTransaction>(
                &self,
                _tx: &mut T,
                _t: &str,
                _r: &Uuid,
            ) -> impl Future<Output = EngineResult<Option<value::Row>>> + Send {
                ready(Ok(None))
            }
            fn encode_row<T: ReadTransaction>(
                &self,
                _tx: &T,
                _t: &str,
                _r: &Uuid,
                _v: &value::Row,
                _c: &[usize],
            ) -> impl Future<Output = EngineResult<Vec<u8>>> + Send {
                ready(Ok(Vec::new()))
            }
            fn conflicted_columns<T: ReadTransaction>(
                &self,
                _tx: &T,
                _t: &str,
                _r: &Uuid,
                _tr: &[(Uuid, value::Row)],
                _tf: &[value::Row],
            ) -> impl Future<Output = EngineResult<Vec<usize>>> + Send {
                ready(Ok(Vec::new()))
            }
            fn conflict_values<T: ReadTransaction>(
                &self,
                _tx: &T,
                _t: &str,
                _r: &Uuid,
            ) -> impl Future<Output = EngineResult<Vec<(usize, Vec<value::Value>)>>> + Send
            {
                ready(Ok(Vec::new()))
            }
            fn encode_resolution<T: ReadTransaction>(
                &self,
                _tx: &T,
                _t: &str,
                _r: &Uuid,
                _v: &value::Row,
                _c: &[usize],
            ) -> impl Future<Output = EngineResult<Vec<u8>>> + Send {
                ready(Ok(Vec::new()))
            }
            fn merge_row<T: WriteTransaction>(
                &self,
                _tx: &mut T,
                _t: &str,
                _r: Uuid,
                _v: &[u8],
            ) -> impl Future<Output = EngineResult<(Option<value::Row>, Option<value::Row>)>> + Send
            {
                ready(Ok((None, None)))
            }
            fn delete_row<T: WriteTransaction>(
                &self,
                _tx: &mut T,
                _t: &str,
                _r: &Uuid,
            ) -> impl Future<Output = EngineResult<(Option<value::Row>, Option<value::Row>)>> + Send
            {
                ready(Ok((None, None)))
            }
            fn row_is_deleted<T: ReadTransaction>(
                &self,
                _tx: &T,
                _t: &str,
                _r: &Uuid,
            ) -> impl Future<Output = EngineResult<bool>> + Send {
                ready(Ok(false))
            }
        }
        impl RowReconciler for SyntheticCodec {
            fn row_ids<'a, T: ReadTransaction>(
                &'a self,
                _tx: &'a T,
                _t: &'a str,
            ) -> impl Stream<Item = EngineResult<Uuid>> + Send + 'a {
                empty_stream()
            }
            fn row_sync_summaries<T: ReadTransaction>(
                &self,
                _tx: &T,
                table: &str,
                _after: Option<Uuid>,
                _limit: Option<usize>,
            ) -> impl Future<Output = EngineResult<Vec<RowSyncSummary>>> + Send {
                let out = if table == "items" {
                    (0u32..500)
                        .map(|i| {
                            let mut b = [0u8; 16];
                            b[12..16].copy_from_slice(&i.to_be_bytes());
                            let heads = vec![[u8::try_from(i % 256).expect("mod 256"); 32]];
                            RowSyncSummary {
                                row: Uuid::from_bytes(b),
                                digest: DocumentDigest::from_heads_and_metadata(&heads, &[]),
                                heads,
                                metadata_digest: DocumentDigest::from_metadata(&[]),
                                deleted: false,
                                retained_bytes: 100,
                            }
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                ready(Ok(out))
            }
            fn export_state<T: ReadTransaction>(
                &self,
                _tx: &T,
                _t: &str,
                _r: Uuid,
                _m: usize,
            ) -> impl Future<Output = EngineResult<Option<Vec<u8>>>> + Send {
                ready(Ok(None))
            }
            fn manifest_digest(
                &self,
                _state: &[u8],
                metadata: &[u8],
            ) -> EngineResult<DocumentDigest> {
                Ok(DocumentDigest::from_metadata(metadata))
            }
            fn merge_state<T: WriteTransaction>(
                &self,
                _tx: &mut T,
                _t: &str,
                _r: Uuid,
                _s: &[u8],
            ) -> impl Future<Output = EngineResult<(Option<value::Row>, Option<value::Row>)>> + Send
            {
                ready(Ok((None, None)))
            }
            fn export_metadata<T: ReadTransaction>(
                &self,
                _tx: &T,
                _t: &str,
                _r: Uuid,
            ) -> impl Future<Output = EngineResult<Vec<u8>>> + Send {
                ready(Ok(Vec::new()))
            }
            fn merge_metadata<T: WriteTransaction>(
                &self,
                _tx: &mut T,
                _t: &str,
                _r: Uuid,
                _m: &[u8],
            ) -> impl Future<Output = EngineResult<()>> + Send {
                ready(Ok(()))
            }
            #[allow(
                clippy::unused_async,
                reason = "matches trait signature while panicking if full inventory is called"
            )]
            async fn change_inventory<T: ReadTransaction>(
                &self,
                _tx: &T,
                _t: &str,
                _r: Uuid,
                _m: usize,
            ) -> EngineResult<Vec<DocumentChangeId>> {
                panic!("v10 discovery must never enumerate full lifetime change inventory");
            }
            fn export_change<T: ReadTransaction>(
                &self,
                _tx: &T,
                _t: &str,
                _r: Uuid,
                _id: &DocumentChangeId,
                _m: usize,
            ) -> impl Future<Output = EngineResult<Option<Vec<u8>>>> + Send {
                ready(Ok(None))
            }
            fn apply_change<T: WriteTransaction>(
                &self,
                _tx: &mut T,
                _t: &str,
                _r: Uuid,
                _id: &DocumentChangeId,
                _p: &[u8],
            ) -> impl Future<Output = EngineResult<(Option<value::Row>, Option<value::Row>)>> + Send
            {
                ready(Ok((None, None)))
            }
        }
        block_on(async {
            let left = Engine::new(InMemoryKernel::new(), SyntheticCodec);
            let right = Engine::new(InMemoryKernel::new(), SyntheticCodec);
            let (tx_lr, rx_lr) = unbounded();
            let (tx_rl, rx_rl) = unbounded();
            let mut ltx = CountingChan {
                tx: tx_lr,
                rx: rx_rl,
                sent_bytes: 0,
            };
            let mut rtx = CountingChan {
                tx: tx_rl,
                rx: rx_lr,
                sent_bytes: 0,
            };
            let cfg = SessionConfig::default();
            let (lres, rres) = join!(
                synchronize(&left, &mut ltx, &cfg, SyncRole::Initiator),
                synchronize(&right, &mut rtx, &cfg, SyncRole::Responder),
            );
            assert!(lres.expect("left sync").completed);
            assert!(rres.expect("right sync").completed);
            assert!(
                ltx.sent_bytes < 10 * 1024 && rtx.sent_bytes < 10 * 1024,
                "expected < 10 KiB wire, got left={} right={}",
                ltx.sent_bytes,
                rtx.sent_bytes
            );
        });
    }

    struct DuplexSlotTx(Sender<Vec<u8>>);
    struct DuplexSlotRx(Receiver<Vec<u8>>);

    impl SyncSender<&'static str> for DuplexSlotTx {
        fn send_frame(&mut self, frame: Vec<u8>) -> BoxFuture<'_, Result<(), &'static str>> {
            Box::pin(async move { self.0.send(frame).await.map_err(|_error| "closed") })
        }
    }

    impl SyncReceiver<&'static str> for DuplexSlotRx {
        fn receive_frame(&mut self) -> BoxFuture<'_, Result<Vec<u8>, &'static str>> {
            Box::pin(async move { self.0.next().await.ok_or("eof") })
        }
    }

    struct DuplexSlotTransport {
        tx: DuplexSlotTx,
        rx: DuplexSlotRx,
    }

    impl SyncTransport for DuplexSlotTransport {
        type Error = &'static str;

        async fn send(&mut self, frame: Vec<u8>) -> Result<(), Self::Error> {
            self.tx.send_frame(frame).await
        }

        async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
            self.rx.receive_frame().await
        }

        fn split_duplex(
            &mut self,
        ) -> Option<(
            &mut dyn SyncSender<Self::Error>,
            &mut dyn SyncReceiver<Self::Error>,
        )> {
            Some((&mut self.tx, &mut self.rx))
        }
    }

    #[test]
    fn duplex_single_slot_channel_completes_without_deadlock_and_pull_pinned_works() {
        block_on(async {
            let left = Engine::new(InMemoryKernel::new(), super::test_support::TestCodec);
            let right = Engine::new(InMemoryKernel::new(), super::test_support::TestCodec);
            let (tx_lr, rx_lr) = channel(1);
            let (tx_rl, rx_rl) = channel(1);
            let mut ltx = DuplexSlotTransport {
                tx: DuplexSlotTx(tx_lr),
                rx: DuplexSlotRx(rx_rl),
            };
            let mut rtx = DuplexSlotTransport {
                tx: DuplexSlotTx(tx_rl),
                rx: DuplexSlotRx(rx_lr),
            };
            let cfg = SessionConfig::default();
            let (lres, rres) = futures::join!(
                synchronize(&left, &mut ltx, &cfg, SyncRole::Initiator),
                synchronize(&right, &mut rtx, &cfg, SyncRole::Responder),
            );
            assert!(lres.expect("left duplex sync").completed);
            assert!(rres.expect("right duplex sync").completed);

            let (tx_lr2, rx_lr2) = channel(1);
            let (tx_rl2, rx_rl2) = channel(1);
            let mut pull_tx = DuplexSlotTransport {
                tx: DuplexSlotTx(tx_lr2),
                rx: DuplexSlotRx(rx_rl2),
            };
            let mut recv_tx = DuplexSlotTransport {
                tx: DuplexSlotTx(tx_rl2),
                rx: DuplexSlotRx(rx_lr2),
            };
            let pinned_tx = left
                .kernel()
                .read_transaction()
                .await
                .expect("pinned read tx");
            let (pull_res, recv_res) = futures::join!(
                synchronize_pull_pinned(&left, &pinned_tx, &mut pull_tx, &cfg, None, None),
                synchronize(&right, &mut recv_tx, &cfg, SyncRole::Initiator),
            );
            assert!(pull_res.expect("pull pinned").completed);
            assert!(recv_res.expect("recv pull").completed);
            let _ = String::new();
        });
    }
}
