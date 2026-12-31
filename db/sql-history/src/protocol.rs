use alloc::{
    string::{String, ToString},
    vec::Vec,
};

use engine::Uuid;
use serde::{Deserialize, Serialize};

use crate::{StateDigest, SyncChangeId, SyncKey};

pub const PROTOCOL_VERSION: u16 = 10;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RangeCursorScope {
    pub resource: String,
    pub peer: String,
    pub scope: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RangeCursor {
    pub scope: RangeCursorScope,
    pub next_after: Option<SyncKey>,
    pub complete: bool,
}

impl RangeCursor {
    #[must_use]
    pub fn new(
        resource: impl Into<String>,
        peer: impl Into<String>,
        scope: impl Into<String>,
    ) -> Self {
        Self {
            scope: RangeCursorScope {
                resource: resource.into(),
                peer: peer.into(),
                scope: scope.into(),
            },
            next_after: None,
            complete: false,
        }
    }

    pub fn reset(&mut self) {
        self.next_after = None;
        self.complete = false;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum SelectionMode {
    All,
    Empty,
    Chunks,
}

/// Whether a session moves rows both ways, or which end of a one-way pull the sender is.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum PullSide {
    Exchange,
    Client,
    Server,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SyncHello {
    pub protocol_version: u16,
    pub max_frame_bytes: u32,
    pub selection_mode: SelectionMode,
    pub resumable: bool,
    pub pull_side: PullSide,
    pub cursor: Option<SyncKey>,
    pub catalog_digest: StateDigest,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SelectionChunk {
    pub tables: Vec<String>,
    pub rows: Vec<(String, Vec<Uuid>)>,
    pub is_final: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TableDictionaryEntry {
    pub id: u32,
    pub name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TableRangeDigest {
    pub table_id: u32,
    pub start: Uuid,
    pub end: Uuid,
    pub count: u32,
    pub digest: StateDigest,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WireRowSummary {
    pub table_id: u32,
    pub row: Uuid,
    pub digest: StateDigest,
    pub heads: Vec<[u8; 32]>,
    pub metadata_digest: StateDigest,
    pub deleted: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RowHeadAncestors {
    pub table_id: u32,
    pub row: Uuid,
    pub ancestors: Vec<[u8; 32]>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[allow(
    clippy::struct_field_names,
    reason = "state_chunk pairs distinctly with metadata_chunk in StateChunk"
)]
pub struct StateChunk {
    pub table_id: u32,
    pub row: Uuid,
    pub digest: StateDigest,
    pub total_state_len: u32,
    pub total_metadata_len: u32,
    pub offset: u32,
    pub metadata_chunk: Vec<u8>,
    pub state_chunk: Vec<u8>,
    pub is_final: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DeltaChunk {
    pub table_id: u32,
    pub row: Uuid,
    pub change_id: SyncChangeId,
    pub total_len: u32,
    pub offset: u32,
    pub payload_chunk: Vec<u8>,
    pub is_final: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WireTombstone {
    pub table_id: u32,
    pub row: Uuid,
    pub digest: StateDigest,
    pub metadata: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SyncIncrementalChange {
    pub table: String,
    pub row: Uuid,
    pub id: SyncChangeId,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct SyncSnapshotRequest {
    pub table_id: u32,
    pub row: Uuid,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum SyncMessage {
    Hello(SyncHello),
    SelectionChunk(SelectionChunk),
    TableDictionary(Vec<TableDictionaryEntry>),
    TableRangeDigests {
        level: u8,
        entries: Vec<TableRangeDigest>,
    },
    RangeDigestsEnd {
        page_end: Option<SyncKey>,
        has_more: bool,
    },
    RowSummaries(Vec<WireRowSummary>),
    HeadAncestors(Vec<RowHeadAncestors>),
    StateChunks(Vec<StateChunk>),
    DeltaChunks(Vec<DeltaChunk>),
    TombstoneBatch(Vec<WireTombstone>),
    RequestSnapshots {
        tables: Vec<TableDictionaryEntry>,
        requests: Vec<SyncSnapshotRequest>,
        is_final: bool,
    },
    PageContinue {
        next_after: Option<SyncKey>,
        pause: bool,
    },
    PhaseEnd,
    Done,
    Abort(String),
}

/// Encodes one sync protocol frame with postcard.
///
/// # Errors
///
/// Returns an error when serialization fails.
pub fn encode_frame(message: &SyncMessage) -> Result<Vec<u8>, String> {
    postcard::to_allocvec(message).map_err(|error| ToString::to_string(&error))
}

/// Decodes one sync protocol frame, rejecting trailing bytes.
///
/// # Errors
///
/// Returns an error when bytes are invalid or have trailing data.
pub fn decode_frame(frame: &[u8]) -> Result<SyncMessage, String> {
    let (message, rest) =
        postcard::take_from_bytes(frame).map_err(|error| ToString::to_string(&error))?;
    if !rest.is_empty() {
        return Err(String::from("trailing bytes in sync message"));
    }
    Ok(message)
}
