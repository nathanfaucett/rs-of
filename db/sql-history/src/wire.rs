use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::{cmp::Ordering, fmt::Display, mem::take};

use engine::{
    ENGINE_INDEX_FIELDS_STORAGE, ENGINE_INDICES_STORAGE, ENGINE_TABLE_FIELDS_STORAGE,
    ENGINE_TABLES_STORAGE, MAX_TABLE_NAME_BYTES, RowSyncSummary, Uuid,
};
use platform::MaybeSend;
use postcard::experimental::serialized_size;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{
    DeltaChunk, RowHeadAncestors, SessionConfig, StateChunk, StateDigest, SyncChangeId, SyncError,
    SyncIncrementalChange, SyncKey, SyncMessage, SyncReceiver, SyncSender, SyncSnapshotRequest,
    SyncStateUnit, SyncTransport, TableDictionaryEntry, TableRangeDigest, WireRowSummary,
    WireTombstone, decode_frame, encode_frame,
};

pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
pub const OUTER_TRANSPORT_FRAMING_OVERHEAD: usize = 4096;
pub const DEFAULT_MAX_FRAME_BYTES: usize = MAX_MESSAGE_BYTES - OUTER_TRANSPORT_FRAMING_OVERHEAD;
pub const MIN_FRAME_BYTES: usize = 256;
pub const DEFAULT_MAX_WORKING_SET_BYTES: usize = 16 * 1024 * 1024;
pub const DEFAULT_MAX_SESSION_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_APPLY_BATCH_BYTES: usize = MAX_MESSAGE_BYTES;
pub const SUB_BUCKET_THRESHOLD: usize = 32;
pub const MIN_BUCKET_ROWS: usize = 8;
pub const MAX_BUCKET_ROWS: usize = 64;
pub const MAX_ANCESTOR_HASHES: usize = 64;

#[must_use]
pub fn catalog_order(table: &str) -> u8 {
    match table {
        ENGINE_TABLES_STORAGE => 0,
        ENGINE_TABLE_FIELDS_STORAGE => 1,
        ENGINE_INDICES_STORAGE => 2,
        ENGINE_INDEX_FIELDS_STORAGE => 3,
        _ => 4,
    }
}

#[must_use]
pub fn canonical_key_cmp(left: &SyncKey, right: &SyncKey) -> Ordering {
    let (
        SyncKey::Row {
            table: left_table,
            row: left_row,
        },
        SyncKey::Row {
            table: right_table,
            row: right_row,
        },
    ) = (left, right);
    catalog_order(left_table)
        .cmp(&catalog_order(right_table))
        .then_with(|| left_table.cmp(right_table))
        .then_with(|| left_row.cmp(right_row))
}

#[must_use]
pub fn range_digest(entries: &[RowSyncSummary]) -> StateDigest {
    let mut hash = Sha256::new();
    hash.update(b"ofdb-sql-range-digest-v10");
    hash.update((entries.len() as u64).to_le_bytes());
    for entry in entries {
        hash.update(entry.row.as_bytes());
        hash.update(entry.digest.0);
    }
    engine::DocumentDigest(hash.finalize().into())
}

#[must_use]
pub fn bucket_boundary(row: &Uuid) -> bool {
    let digest = Sha256::digest(row.as_bytes());
    digest[0].is_multiple_of(16)
}

#[must_use]
pub fn partition_range_buckets(
    table_id: u32,
    entries: &[RowSyncSummary],
) -> Vec<(TableRangeDigest, &[RowSyncSummary])> {
    if entries.is_empty() {
        return Vec::new();
    }
    let mut buckets = Vec::new();
    let mut start = 0usize;
    for index in 0..entries.len() {
        let len = index - start + 1;
        let last = index + 1 == entries.len();
        let cut = last
            || len >= MAX_BUCKET_ROWS
            || (len >= MIN_BUCKET_ROWS && bucket_boundary(&entries[index].row));
        if cut {
            let slice = &entries[start..=index];
            buckets.push((
                TableRangeDigest {
                    table_id,
                    start: slice[0].row,
                    end: slice[slice.len() - 1].row,
                    count: u32::try_from(slice.len()).unwrap_or(u32::MAX),
                    digest: range_digest(slice),
                },
                slice,
            ));
            start = index + 1;
        }
    }
    buckets
}

#[derive(Default)]
pub struct TableDictWriter {
    by_name: BTreeMap<String, u32>,
    pending: Vec<TableDictionaryEntry>,
    next_id: u32,
}

impl TableDictWriter {
    pub fn intern(&mut self, table: &str) -> Result<u32, String> {
        if let Some(&id) = self.by_name.get(table) {
            return Ok(id);
        }
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| String::from("table dictionary ID overflow"))?;
        self.by_name.insert(String::from(table), id);
        self.pending.push(TableDictionaryEntry {
            id,
            name: String::from(table),
        });
        Ok(id)
    }

    /// The table that `id` was interned for, or an empty name.
    #[must_use]
    pub fn name(&self, id: u32) -> &str {
        self.by_name
            .iter()
            .find_map(|(name, interned)| (*interned == id).then_some(name.as_str()))
            .unwrap_or_default()
    }

    #[must_use]
    pub fn take_pending(&mut self) -> Vec<TableDictionaryEntry> {
        take(&mut self.pending)
    }
}

/// Rejects a peer's table name before any row key copies it.
pub fn validate_table_name(name: &str) -> Result<(), String> {
    if name.len() > MAX_TABLE_NAME_BYTES {
        return Err(format!("table name exceeds {MAX_TABLE_NAME_BYTES} bytes"));
    }
    Ok(())
}

#[derive(Default)]
pub struct TableDictReader {
    by_id: BTreeMap<u32, String>,
    names: BTreeSet<String>,
}

impl TableDictReader {
    pub fn insert_entries(&mut self, entries: Vec<TableDictionaryEntry>) -> Result<(), String> {
        for entry in entries {
            validate_table_name(&entry.name)?;
            if self.by_id.contains_key(&entry.id) || !self.names.insert(entry.name.clone()) {
                return Err(format!("duplicate table dictionary entry {}", entry.id));
            }
            self.by_id.insert(entry.id, entry.name);
        }
        Ok(())
    }

    pub fn resolve(&self, id: u32) -> Result<&str, String> {
        self.by_id
            .get(&id)
            .map(String::as_str)
            .ok_or_else(|| format!("unknown table dictionary ID {id}"))
    }
}

#[allow(
    clippy::struct_field_names,
    reason = "every ReceiveBudget field counts bytes with distinct bounds"
)]
pub struct ReceiveBudget {
    working_set_bytes: usize,
    max_working_set_bytes: usize,
    page_key_bytes: usize,
    session_wire_bytes: usize,
    max_session_wire_bytes: usize,
    max_frame_bytes: usize,
}

impl ReceiveBudget {
    #[must_use]
    pub fn new(config: &SessionConfig) -> Self {
        Self {
            working_set_bytes: 0,
            max_working_set_bytes: config.max_working_set_bytes,
            page_key_bytes: 0,
            session_wire_bytes: 0,
            max_session_wire_bytes: config.max_session_bytes,
            max_frame_bytes: config.max_frame_bytes.min(MAX_MESSAGE_BYTES),
        }
    }

    pub fn set_max_frame_bytes(&mut self, max: usize) {
        self.max_frame_bytes = max.min(MAX_MESSAGE_BYTES);
    }

    #[must_use]
    pub const fn max_frame_bytes(&self) -> usize {
        self.max_frame_bytes
    }

    #[must_use]
    pub const fn session_wire_bytes(&self) -> usize {
        self.session_wire_bytes
    }

    #[cfg(test)]
    #[must_use]
    pub const fn working_set_bytes(&self) -> usize {
        self.working_set_bytes
    }

    pub const fn charge_frame<E>(&mut self, frame_len: usize) -> Result<(), SyncError<E>> {
        let next = self.session_wire_bytes.saturating_add(frame_len);
        if next > self.max_session_wire_bytes {
            return Err(SyncError::SessionTooLarge {
                size: next,
                max: self.max_session_wire_bytes,
            });
        }
        self.session_wire_bytes = next;
        Ok(())
    }

    pub const fn charge_working_set<E>(&mut self, bytes: usize) -> Result<(), SyncError<E>> {
        let next = self.working_set_bytes.saturating_add(bytes);
        if next > self.max_working_set_bytes {
            return Err(SyncError::SessionTooLarge {
                size: next,
                max: self.max_working_set_bytes,
            });
        }
        self.working_set_bytes = next;
        Ok(())
    }

    pub const fn refund_working_set(&mut self, bytes: usize) {
        self.working_set_bytes = self.working_set_bytes.saturating_sub(bytes);
    }

    /// Charges a row key that stays in memory until the page ends.
    pub fn retain_page_key<E>(&mut self, bytes: usize) -> Result<(), SyncError<E>> {
        self.charge_working_set(bytes)?;
        self.page_key_bytes = self.page_key_bytes.saturating_add(bytes);
        Ok(())
    }

    pub const fn release_page(&mut self) {
        self.refund_working_set(self.page_key_bytes);
        self.page_key_bytes = 0;
    }

    pub fn decode_and_charge<E>(
        &mut self,
        frame: &[u8],
    ) -> Result<(SyncMessage, usize), SyncError<E>> {
        if frame.len() > self.max_frame_bytes {
            return Err(SyncError::MessageTooLarge {
                size: frame.len(),
                max: self.max_frame_bytes,
            });
        }
        self.charge_frame(frame.len())?;
        let message = decode_frame(frame).map_err(SyncError::Protocol)?;
        let retained = retained_message_bytes(&message);
        self.charge_working_set(retained)?;
        Ok((message, retained))
    }

    pub async fn receive<T>(
        &mut self,
        transport: &mut T,
    ) -> Result<(SyncMessage, usize), SyncError<T::Error>>
    where
        T: SyncTransport + MaybeSend,
        T::Error: Display + MaybeSend,
    {
        let frame = transport.receive().await.map_err(SyncError::Transport)?;
        match self.decode_and_charge(&frame) {
            Ok(pair) => Ok(pair),
            Err(error) => {
                if matches!(
                    error,
                    SyncError::SessionTooLarge { .. } | SyncError::MessageTooLarge { .. }
                ) {
                    send_abort(transport, self.max_frame_bytes, error.to_string()).await;
                }
                Err(error)
            }
        }
    }
}

/// The memory that one retained row key costs.
#[must_use]
pub const fn retained_key_bytes(table: &str) -> usize {
    table.len().saturating_add(size_of::<SyncKey>())
}

#[must_use]
pub fn retained_message_bytes(message: &SyncMessage) -> usize {
    match message {
        SyncMessage::Hello(_)
        | SyncMessage::RangeDigestsEnd { .. }
        | SyncMessage::PageContinue { .. }
        | SyncMessage::PhaseEnd
        | SyncMessage::Done => 0,
        SyncMessage::SelectionChunk(chunk) => chunk
            .tables
            .iter()
            .fold(0usize, |acc, t| {
                acc.saturating_add(t.len()).saturating_add(32)
            })
            .saturating_add(chunk.rows.iter().fold(0usize, |acc, (t, ids)| {
                acc.saturating_add(t.len())
                    .saturating_add(ids.len().saturating_mul(16))
                    .saturating_add(32)
            })),
        SyncMessage::TableDictionary(entries) => entries.iter().fold(0usize, |acc, entry| {
            acc.saturating_add(entry.name.len()).saturating_add(32)
        }),
        SyncMessage::TableRangeDigests { entries, .. } => {
            entries.len().saturating_mul(size_of::<TableRangeDigest>())
        }
        SyncMessage::RowSummaries(entries) => entries.iter().fold(0usize, |acc, entry| {
            acc.saturating_add(size_of::<WireRowSummary>())
                .saturating_add(entry.heads.len().saturating_mul(32))
        }),
        SyncMessage::HeadAncestors(entries) => entries.iter().fold(0usize, |acc, entry| {
            acc.saturating_add(size_of::<RowHeadAncestors>())
                .saturating_add(entry.ancestors.len().saturating_mul(32))
        }),
        SyncMessage::StateChunks(chunks) => chunks.iter().fold(0usize, |acc, chunk| {
            acc.saturating_add(size_of::<StateChunk>())
                .saturating_add(chunk.state_chunk.len())
                .saturating_add(chunk.metadata_chunk.len())
        }),
        SyncMessage::DeltaChunks(chunks) => chunks.iter().fold(0usize, |acc, chunk| {
            acc.saturating_add(size_of::<DeltaChunk>())
                .saturating_add(chunk.change_id.0.len())
                .saturating_add(chunk.payload_chunk.len())
        }),
        SyncMessage::TombstoneBatch(items) => items.iter().fold(0usize, |acc, item| {
            acc.saturating_add(size_of::<WireTombstone>())
                .saturating_add(item.metadata.len())
        }),
        SyncMessage::RequestSnapshots {
            tables, requests, ..
        } => tables
            .iter()
            .fold(0usize, |acc, t| {
                acc.saturating_add(t.name.len()).saturating_add(32)
            })
            .saturating_add(
                requests
                    .len()
                    .saturating_mul(size_of::<SyncSnapshotRequest>()),
            ),
        SyncMessage::Abort(reason) => reason.len(),
    }
}

fn truncate_abort_reason(mut reason: String, max_frame_bytes: usize) -> SyncMessage {
    let limit = max_frame_bytes.min(MAX_MESSAGE_BYTES);
    loop {
        let candidate = SyncMessage::Abort(reason.clone());
        if serialized_size(&candidate).is_ok_and(|size| size <= limit) {
            return candidate;
        }
        if reason.is_empty() {
            return SyncMessage::Abort(String::new());
        }
        let target = reason.len() / 2;
        let mut end = target;
        while end > 0 && !reason.is_char_boundary(end) {
            end -= 1;
        }
        reason.truncate(end);
    }
}

pub async fn send_abort<T>(transport: &mut T, max_frame_bytes: usize, reason: String)
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let message = truncate_abort_reason(reason, max_frame_bytes);
    if let Ok(frame) = encode_frame(&message) {
        let _ = transport.send(frame).await;
    }
}

pub async fn send_abort_on<E>(
    sender: &mut dyn SyncSender<E>,
    max_frame_bytes: usize,
    reason: String,
) where
    E: Display + MaybeSend,
{
    let message = truncate_abort_reason(reason, max_frame_bytes);
    if let Ok(frame) = encode_frame(&message) {
        let _ = sender.send_frame(frame).await;
    }
}

pub async fn send_message<T>(
    transport: &mut T,
    max_frame_bytes: usize,
    message: &SyncMessage,
) -> Result<usize, SyncError<T::Error>>
where
    T: SyncTransport + MaybeSend,
    T::Error: Display + MaybeSend,
{
    let limit = max_frame_bytes.min(MAX_MESSAGE_BYTES);
    let size = serialized_size(message).map_err(|error| SyncError::Protocol(error.to_string()))?;
    if size > limit {
        let error = SyncError::MessageTooLarge { size, max: limit };
        send_abort(transport, limit, error.to_string()).await;
        return Err(error);
    }
    let frame = encode_frame(message).map_err(SyncError::Protocol)?;
    let sent = frame.len();
    transport.send(frame).await.map_err(SyncError::Transport)?;
    Ok(sent)
}

pub async fn send_message_on<E>(
    sender: &mut dyn SyncSender<E>,
    max_frame_bytes: usize,
    message: &SyncMessage,
) -> Result<usize, SyncError<E>>
where
    E: Display + MaybeSend,
{
    let limit = max_frame_bytes.min(MAX_MESSAGE_BYTES);
    let size = serialized_size(message).map_err(|error| SyncError::Protocol(error.to_string()))?;
    if size > limit {
        let error = SyncError::MessageTooLarge { size, max: limit };
        send_abort_on(sender, limit, error.to_string()).await;
        return Err(error);
    }
    let frame = encode_frame(message).map_err(SyncError::Protocol)?;
    let sent = frame.len();
    sender
        .send_frame(frame)
        .await
        .map_err(SyncError::Transport)?;
    Ok(sent)
}

pub fn batch_frames<U, F>(
    items: &[U],
    max_units: usize,
    max_frame_bytes: usize,
    wrap: F,
) -> Result<Vec<SyncMessage>, String>
where
    U: Serialize + Clone,
    F: Fn(Vec<U>) -> SyncMessage,
{
    let limit = max_frame_bytes.min(MAX_MESSAGE_BYTES);
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let empty_size = serialized_size(&wrap(Vec::new())).map_err(|e| e.to_string())? - 1;
    let mut frames = Vec::new();
    let mut current: Vec<U> = Vec::new();
    let mut payload_bytes = 0usize;
    for item in items {
        let item_size = serialized_size(item).map_err(|e| e.to_string())?;
        let next_count = current.len() + 1;
        let next_prefix = serialized_size(&next_count).map_err(|e| e.to_string())?;
        if !current.is_empty()
            && (next_count > max_units
                || empty_size + next_prefix + payload_bytes + item_size > limit)
        {
            frames.push(wrap(take(&mut current)));
            payload_bytes = 0;
        }
        let single_prefix = serialized_size(&(current.len() + 1)).map_err(|e| e.to_string())?;
        if empty_size + single_prefix + payload_bytes + item_size > limit {
            return Err(format!(
                "single item of {} bytes exceeds frame limit {}",
                empty_size + single_prefix + item_size,
                limit
            ));
        }
        payload_bytes += item_size;
        current.push(item.clone());
    }
    if !current.is_empty() {
        frames.push(wrap(current));
    }
    Ok(frames)
}

pub fn chunk_state_unit(
    table_id: u32,
    row: Uuid,
    digest: StateDigest,
    state: &[u8],
    metadata: &[u8],
    max_frame_bytes: usize,
) -> Result<Vec<StateChunk>, String> {
    let limit = max_frame_bytes.min(MAX_MESSAGE_BYTES);
    let total_state_len =
        u32::try_from(state.len()).map_err(|_error| String::from("state overflow"))?;
    let total_metadata_len =
        u32::try_from(metadata.len()).map_err(|_error| String::from("metadata overflow"))?;
    let overhead = serialized_size(&SyncMessage::StateChunks(vec![StateChunk {
        table_id,
        row,
        digest,
        total_state_len,
        total_metadata_len,
        offset: total_state_len.max(total_metadata_len),
        metadata_chunk: Vec::new(),
        state_chunk: Vec::new(),
        is_final: true,
    }]))
    .map_err(|e| e.to_string())?
        + 16;
    if limit <= overhead {
        return Err(format!(
            "frame limit {limit} too small for state chunk header"
        ));
    }
    let avail = limit - overhead;
    if state.is_empty() && metadata.is_empty() {
        return Ok(vec![StateChunk {
            table_id,
            row,
            digest,
            total_state_len: 0,
            total_metadata_len: 0,
            offset: 0,
            metadata_chunk: Vec::new(),
            state_chunk: Vec::new(),
            is_final: true,
        }]);
    }
    let mut chunks = Vec::new();
    let mut meta_pos = 0usize;
    let mut state_pos = 0usize;
    let mut offset = 0usize;
    while meta_pos < metadata.len() || state_pos < state.len() {
        let meta_take = (metadata.len() - meta_pos).min(avail);
        let remaining = avail - meta_take;
        let state_take = (state.len() - state_pos).min(remaining);
        let next_meta = meta_pos + meta_take;
        let next_state = state_pos + state_take;
        let is_final = next_meta == metadata.len() && next_state == state.len();
        chunks.push(StateChunk {
            table_id,
            row,
            digest,
            total_state_len,
            total_metadata_len,
            offset: u32::try_from(offset).map_err(|_error| String::from("offset overflow"))?,
            metadata_chunk: metadata[meta_pos..next_meta].to_vec(),
            state_chunk: state[state_pos..next_state].to_vec(),
            is_final,
        });
        offset = offset.saturating_add(meta_take + state_take);
        meta_pos = next_meta;
        state_pos = next_state;
    }
    Ok(chunks)
}

pub fn chunk_delta(
    table_id: u32,
    row: Uuid,
    change_id: &SyncChangeId,
    payload: &[u8],
    max_frame_bytes: usize,
) -> Result<Vec<DeltaChunk>, String> {
    let limit = max_frame_bytes.min(MAX_MESSAGE_BYTES);
    let total_len =
        u32::try_from(payload.len()).map_err(|_error| String::from("delta overflow"))?;
    let overhead = serialized_size(&SyncMessage::DeltaChunks(vec![DeltaChunk {
        table_id,
        row,
        change_id: change_id.clone(),
        total_len,
        offset: total_len,
        payload_chunk: Vec::new(),
        is_final: true,
    }]))
    .map_err(|e| e.to_string())?
        + 16;
    if limit <= overhead {
        return Err(format!(
            "frame limit {limit} too small for delta chunk header"
        ));
    }
    let avail = limit - overhead;
    if payload.is_empty() {
        return Err(String::from("empty delta payload"));
    }
    let mut chunks = Vec::new();
    let mut pos = 0usize;
    while pos < payload.len() {
        let take_len = (payload.len() - pos).min(avail);
        let next = pos + take_len;
        chunks.push(DeltaChunk {
            table_id,
            row,
            change_id: change_id.clone(),
            total_len,
            offset: u32::try_from(pos).map_err(|_error| String::from("offset overflow"))?,
            payload_chunk: payload[pos..next].to_vec(),
            is_final: next == payload.len(),
        });
        pos = next;
    }
    Ok(chunks)
}

struct ActiveStateAssembly {
    table: String,
    row: Uuid,
    digest: StateDigest,
    total_state_len: usize,
    total_metadata_len: usize,
    offset: usize,
    metadata: Vec<u8>,
    state: Vec<u8>,
}

pub struct StateChunkReassembler {
    max_row_history_bytes: usize,
    active: Option<ActiveStateAssembly>,
}

impl StateChunkReassembler {
    #[must_use]
    pub const fn new(max_row_history_bytes: usize) -> Self {
        Self {
            max_row_history_bytes,
            active: None,
        }
    }

    pub fn push(
        &mut self,
        table: &str,
        chunk: &StateChunk,
    ) -> Result<Option<SyncStateUnit>, String> {
        let total_state = chunk.total_state_len as usize;
        let total_meta = chunk.total_metadata_len as usize;
        if total_state.saturating_add(total_meta) > self.max_row_history_bytes {
            return Err(format!(
                "state unit {} exceeds max_row_history_bytes {}",
                total_state.saturating_add(total_meta),
                self.max_row_history_bytes
            ));
        }
        let assembly = match self.active.as_mut() {
            None => {
                if chunk.offset != 0 {
                    return Err(String::from("state chunk must start at offset 0"));
                }
                self.active = Some(ActiveStateAssembly {
                    table: String::from(table),
                    row: chunk.row,
                    digest: chunk.digest,
                    total_state_len: total_state,
                    total_metadata_len: total_meta,
                    offset: 0,
                    metadata: Vec::new(),
                    state: Vec::new(),
                });
                self.active.as_mut().expect("active state assembly created")
            }
            Some(existing) => {
                if existing.table != table
                    || existing.row != chunk.row
                    || existing.digest != chunk.digest
                    || existing.total_state_len != total_state
                    || existing.total_metadata_len != total_meta
                {
                    return Err(String::from("interleaved or mismatched state chunk"));
                }
                existing
            }
        };
        if chunk.offset as usize != assembly.offset {
            return Err(String::from("non-contiguous state chunk offset"));
        }
        if assembly
            .metadata
            .len()
            .saturating_add(chunk.metadata_chunk.len())
            > assembly.total_metadata_len
            || assembly.state.len().saturating_add(chunk.state_chunk.len())
                > assembly.total_state_len
        {
            return Err(String::from("state chunk exceeds declared length"));
        }
        if !chunk.state_chunk.is_empty()
            && assembly
                .metadata
                .len()
                .saturating_add(chunk.metadata_chunk.len())
                != assembly.total_metadata_len
        {
            return Err(String::from(
                "state bytes arrived before metadata completed",
            ));
        }
        let delta = chunk.metadata_chunk.len() + chunk.state_chunk.len();
        assembly.metadata.extend_from_slice(&chunk.metadata_chunk);
        assembly.state.extend_from_slice(&chunk.state_chunk);
        assembly.offset = assembly.offset.saturating_add(delta);
        if chunk.is_final {
            let done = self.active.take().expect("active assembly present");
            if done.metadata.len() != done.total_metadata_len
                || done.state.len() != done.total_state_len
            {
                return Err(String::from("incomplete state chunk assembly"));
            }
            return Ok(Some(SyncStateUnit::with_digest(
                SyncKey::Row {
                    table: done.table,
                    row: done.row,
                },
                done.state,
                done.metadata,
                done.digest,
            )));
        }
        Ok(None)
    }

    #[must_use]
    pub const fn has_pending(&self) -> bool {
        self.active.is_some()
    }
}

struct ActiveDeltaAssembly {
    table: String,
    row: Uuid,
    change_id: SyncChangeId,
    total_len: usize,
    payload: Vec<u8>,
}

pub struct DeltaChunkReassembler {
    max_row_history_bytes: usize,
    active: Option<ActiveDeltaAssembly>,
}

impl DeltaChunkReassembler {
    #[must_use]
    pub const fn new(max_row_history_bytes: usize) -> Self {
        Self {
            max_row_history_bytes,
            active: None,
        }
    }

    pub fn push(
        &mut self,
        table: &str,
        chunk: DeltaChunk,
    ) -> Result<Option<SyncIncrementalChange>, String> {
        let total_len = chunk.total_len as usize;
        if total_len == 0 || total_len > self.max_row_history_bytes {
            return Err(format!(
                "delta {} exceeds max_row_history_bytes {}",
                total_len, self.max_row_history_bytes
            ));
        }
        let assembly = match self.active.as_mut() {
            None => {
                if chunk.offset != 0 {
                    return Err(String::from("delta chunk must start at offset 0"));
                }
                self.active = Some(ActiveDeltaAssembly {
                    table: String::from(table),
                    row: chunk.row,
                    change_id: chunk.change_id,
                    total_len,
                    payload: Vec::new(),
                });
                self.active.as_mut().expect("active delta assembly created")
            }
            Some(existing) => {
                if existing.table != table
                    || existing.row != chunk.row
                    || existing.change_id != chunk.change_id
                    || existing.total_len != total_len
                {
                    return Err(String::from("interleaved or mismatched delta chunk"));
                }
                existing
            }
        };
        if chunk.offset as usize != assembly.payload.len() {
            return Err(String::from("non-contiguous delta chunk offset"));
        }
        if assembly
            .payload
            .len()
            .saturating_add(chunk.payload_chunk.len())
            > assembly.total_len
        {
            return Err(String::from("delta chunk exceeds declared length"));
        }
        assembly.payload.extend_from_slice(&chunk.payload_chunk);
        if chunk.is_final {
            let done = self.active.take().expect("active assembly present");
            if done.payload.len() != done.total_len {
                return Err(String::from("incomplete delta chunk assembly"));
            }
            return Ok(Some(SyncIncrementalChange {
                table: done.table,
                row: done.row,
                id: done.change_id,
                payload: done.payload,
            }));
        }
        Ok(None)
    }

    #[must_use]
    pub const fn has_pending(&self) -> bool {
        self.active.is_some()
    }
}

pub struct DirectTransportSender<'a, T>(pub &'a mut T);
pub struct DirectTransportReceiver<'a, T>(pub &'a mut T);

impl<T> SyncSender<T::Error> for DirectTransportSender<'_, T>
where
    T: SyncTransport + MaybeSend,
{
    fn send_frame(&mut self, frame: Vec<u8>) -> platform::BoxFuture<'_, Result<(), T::Error>> {
        Box::pin(self.0.send(frame))
    }
}

impl<T> SyncReceiver<T::Error> for DirectTransportReceiver<'_, T>
where
    T: SyncTransport + MaybeSend,
{
    fn receive_frame(&mut self) -> platform::BoxFuture<'_, Result<Vec<u8>, T::Error>> {
        Box::pin(self.0.receive())
    }
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, string::String, vec, vec::Vec};
    use core::{
        future::ready,
        pin::Pin,
        task::{Context, Poll},
    };

    use engine::{DocumentDigest, RowSyncSummary, Uuid};
    use futures::executor::block_on;

    use super::{
        DEFAULT_MAX_FRAME_BYTES, DeltaChunkReassembler, MAX_BUCKET_ROWS, MAX_MESSAGE_BYTES,
        MIN_BUCKET_ROWS, OUTER_TRANSPORT_FRAMING_OVERHEAD, ReceiveBudget, StateChunkReassembler,
        TableDictReader, TableDictWriter, chunk_delta, chunk_state_unit, partition_range_buckets,
        send_abort,
    };
    use crate::{SessionConfig, SyncChangeId, SyncError, SyncMessage, SyncTransport, decode_frame};

    struct YieldingAbortTransport {
        pending_left: usize,
        sent: Vec<Vec<u8>>,
    }

    struct YieldSend<'a> {
        transport: &'a mut YieldingAbortTransport,
        frame: Option<Vec<u8>>,
    }

    impl Future for YieldSend<'_> {
        type Output = Result<(), &'static str>;

        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            if self.transport.pending_left > 0 {
                self.transport.pending_left -= 1;
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
            if let Some(frame) = self.frame.take() {
                self.transport.sent.push(frame);
            }
            Poll::Ready(Ok(()))
        }
    }

    impl SyncTransport for YieldingAbortTransport {
        type Error = &'static str;

        fn receive(&mut self) -> impl Future<Output = Result<Vec<u8>, Self::Error>> + Send {
            ready(Err("unexpected receive"))
        }

        fn send(&mut self, frame: Vec<u8>) -> impl Future<Output = Result<(), Self::Error>> + Send {
            YieldSend {
                transport: self,
                frame: Some(frame),
            }
        }
    }

    #[test]
    fn frame_budget_accounts_for_outer_overhead_and_table_dict_rejects_dups() {
        assert_eq!(
            DEFAULT_MAX_FRAME_BYTES,
            MAX_MESSAGE_BYTES - OUTER_TRANSPORT_FRAMING_OVERHEAD
        );
        let mut writer = TableDictWriter::default();
        assert_eq!(writer.intern("alpha").expect("intern alpha"), 0);
        assert_eq!(writer.intern("alpha").expect("reuse alpha"), 0);
        assert_eq!(writer.intern("beta").expect("intern beta"), 1);
        let entries = writer.take_pending();
        assert_eq!(entries.len(), 2);

        let mut reader = TableDictReader::default();
        reader.insert_entries(entries.clone()).expect("insert dict");
        assert_eq!(reader.resolve(0).expect("resolve 0"), "alpha");
        assert_eq!(reader.resolve(1).expect("resolve 1"), "beta");
        reader.resolve(2).expect_err("unknown id rejected");
        reader
            .insert_entries(entries)
            .expect_err("duplicate dict rejected");
    }

    #[test]
    fn content_defined_buckets_preserve_downstream_boundaries_after_prefix_insert() {
        let make = |i: u32| {
            let mut bytes = [0u8; 16];
            bytes[12..16].copy_from_slice(&i.to_be_bytes());
            let row = Uuid::from_bytes(bytes);
            RowSyncSummary {
                row,
                digest: DocumentDigest([u8::try_from(i % 256).expect("mod 256"); 32]),
                heads: Vec::new(),
                metadata_digest: DocumentDigest([0; 32]),
                deleted: false,
                retained_bytes: 16,
            }
        };
        let mut rows: Vec<_> = (1u32..=500).map(make).collect();
        let before = partition_range_buckets(0, &rows);
        assert!(before.len() >= 8);
        for (index, (_, bucket_rows)) in before.iter().enumerate() {
            assert!((1..=MAX_BUCKET_ROWS).contains(&bucket_rows.len()));
            if index + 1 < before.len() {
                assert!(bucket_rows.len() >= MIN_BUCKET_ROWS);
            }
        }
        let before_last = before.last().expect("before last").0.clone();
        rows.insert(0, make(0));
        let after = partition_range_buckets(0, &rows);
        assert_eq!(
            before_last.digest,
            after.last().expect("after last").0.digest
        );
        assert_eq!(before_last.start, after.last().expect("after last").0.start);
    }

    #[test]
    fn state_and_delta_chunk_reassemblers_round_trip_and_reject_invalid_lengths() {
        let row = Uuid::from_bytes([7; 16]);
        let state = vec![0x5a; 10_000];
        let meta = vec![0x33; 1_500];
        let digest = DocumentDigest([9; 32]);
        let chunks = chunk_state_unit(0, row, digest, &state, &meta, 2048).expect("chunk state");
        assert!(chunks.len() > 4);
        let mut reassembler = StateChunkReassembler::new(20_000);
        let mut unit = None;
        for chunk in chunks {
            unit = reassembler.push("items", &chunk).expect("push state chunk");
        }
        let unit = unit.expect("assembled state unit");
        assert_eq!(unit.state, state);
        assert_eq!(unit.metadata, meta);
        assert_eq!(unit.digest, digest);

        let mut bad = StateChunkReassembler::new(1024);
        let huge =
            chunk_state_unit(0, row, digest, &vec![1; 2000], &[], 4096).expect("huge chunks");
        bad.push("items", &huge[0])
            .expect_err("oversized state chunk rejected");

        let delta = vec![0x42; 9_000];
        let id = SyncChangeId(vec![1; 32]);
        let dchunks = chunk_delta(0, row, &id, &delta, 2048).expect("chunk delta");
        assert!(dchunks.len() > 4);
        let mut dreasm = DeltaChunkReassembler::new(20_000);
        let mut done = None;
        for chunk in dchunks {
            done = dreasm.push("items", chunk).expect("push delta chunk");
        }
        let done = done.expect("assembled delta");
        assert_eq!(done.payload, delta);
        assert_eq!(done.id, id);
    }

    #[test]
    fn receive_budget_refunds_working_set_and_awaits_yielding_abort() {
        block_on(async {
            let config = SessionConfig {
                max_session_bytes: 32 * 1024 * 1024,
                max_working_set_bytes: 4 * 1024 * 1024,
                ..SessionConfig::default()
            };
            let mut budget = ReceiveBudget::new(&config);
            for _ in 0..20 {
                budget.charge_frame::<&str>(1024 * 1024).expect("wire ok");
                budget
                    .charge_working_set::<&str>(1024 * 1024)
                    .expect("ws ok");
                budget.refund_working_set(1024 * 1024);
            }
            assert_eq!(budget.session_wire_bytes(), 20 * 1024 * 1024);
            assert_eq!(budget.working_set_bytes(), 0);
            assert!(matches!(
                budget.charge_working_set::<&str>(5 * 1024 * 1024),
                Err(SyncError::SessionTooLarge { .. })
            ));

            let mut transport = YieldingAbortTransport {
                pending_left: 2,
                sent: Vec::new(),
            };
            send_abort(&mut transport, 1024, String::from("budget exceeded")).await;
            assert_eq!(transport.sent.len(), 1);
            let decoded = decode_frame(&transport.sent[0]).expect("decode abort");
            assert_eq!(decoded, SyncMessage::Abort(String::from("budget exceeded")));
            let _ = Box::new(0);
        });
    }
}
