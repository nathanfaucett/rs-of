use core::{
    convert::Infallible,
    fmt::{self, Display},
};

use kv_store::{DocumentChangeKey, MAX_MERGED_HISTORY_CHANGES};
use serde::{Deserialize, Serialize};

use super::bounded;

/// Maximum owner frame size. Adapters with envelopes deduct those bytes.
pub const MAX_SYNC_FRAME_BYTES: usize = 1024 * 1024;

// Negotiation can only lower these, so decode enforces them for every peer.
const MAX_INVENTORY_ENTRIES: usize = 256;
const MAX_BATCH_ITEMS: usize = 128;
// A selected range holds the union of one key page from each peer.
const MAX_RANGE_KEYS: usize = 2 * MAX_INVENTORY_ENTRIES;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvSnapshot {
    pub key: DocumentChangeKey,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvManifest {
    pub id: Vec<u8>,
    pub head_digest: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvHeads {
    pub id: Vec<u8>,
    #[serde(deserialize_with = "bounded::items::<_, _, MAX_MERGED_HISTORY_CHANGES>")]
    pub heads: Vec<[u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvChange {
    pub hash: [u8; 32],
    #[serde(deserialize_with = "bounded::items::<_, _, MAX_MERGED_HISTORY_CHANGES>")]
    pub deps: Vec<[u8; 32]>,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvChanges {
    pub id: Vec<u8>,
    #[serde(deserialize_with = "bounded::items::<_, _, MAX_MERGED_HISTORY_CHANGES>")]
    pub changes: Vec<KvChange>,
}

/// In-memory resume state. Keep one instance per authorized peer, Resource, and Replica lifetime.
#[derive(Debug, Default)]
pub struct Continuation {
    pub point: Option<ResumePoint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumePoint {
    pub through: String,
    pub digest: [u8; 32],
}

pub trait SyncTransport {
    type Error;

    /// Supplies optional state for reconnecting to this exact authorized broad exchange.
    fn continuation(&mut self) -> Option<&mut Continuation> {
        None
    }

    fn receive(
        &mut self,
    ) -> impl Future<Output = Result<Vec<u8>, Self::Error>> + platform::MaybeSend;

    /// Checks a complete reconstructed Changes or Snapshots batch before publication.
    ///
    /// # Errors
    ///
    /// Returns the owner's validation error if the batch is not allowed.
    fn validate_batch(&self, _batch: &Message) -> Result<(), Self::Error> {
        Ok(())
    }

    fn send(
        &mut self,
        frame: Vec<u8>,
    ) -> impl Future<Output = Result<(), Self::Error>> + platform::MaybeSend;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncRole {
    Initiator,
    Responder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[allow(
    clippy::struct_field_names,
    reason = "the public protocol configuration uses consistent max-prefixed names"
)]
pub struct Config {
    pub max_frame_bytes: usize,
    pub max_snapshots_per_batch: usize,
    /// Maximum wire and working bytes for one pending message or data batch.
    pub max_session_bytes: usize,
    /// Maximum decoded discovery bytes per key range.
    pub max_inventory_bytes: usize,
    /// Maximum number of discovery entries per page.
    pub max_inventory_entries: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_frame_bytes: MAX_SYNC_FRAME_BYTES,
            max_snapshots_per_batch: MAX_BATCH_ITEMS,
            max_session_bytes: 64 * 1024 * 1024,
            max_inventory_bytes: 1024 * 1024,
            max_inventory_entries: MAX_INVENTORY_ENTRIES,
        }
    }
}

impl Config {
    #[must_use]
    pub fn shared(self, peer: Self) -> Self {
        let defaults = Self::default();
        Self {
            max_frame_bytes: self
                .max_frame_bytes
                .min(peer.max_frame_bytes)
                .min(MAX_SYNC_FRAME_BYTES),
            max_snapshots_per_batch: self
                .max_snapshots_per_batch
                .min(peer.max_snapshots_per_batch)
                .min(defaults.max_snapshots_per_batch),
            max_session_bytes: self
                .max_session_bytes
                .min(peer.max_session_bytes)
                .min(defaults.max_session_bytes),
            max_inventory_bytes: self
                .max_inventory_bytes
                .min(peer.max_inventory_bytes)
                .min(defaults.max_inventory_bytes),
            max_inventory_entries: self
                .max_inventory_entries
                .min(peer.max_inventory_entries)
                .min(defaults.max_inventory_entries),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error<E> {
    /// Caller authorization or cancellation check failed.
    PreApply(String),
    BatchRejected(E),
    Transport(E),
    /// The local read or transaction changed during reconciliation. Retry on a fresh transport.
    Interrupted,
    Codec(String),
    InvalidFrame,
    FrameTooLarge,
    SessionTooLarge {
        size: usize,
        max: usize,
    },
    Capacity {
        item: &'static str,
        max: usize,
    },
    Validation(String),
    /// The peer rejected the exchange before confirming a batch.
    Rejected(Rejection),
    UnexpectedMessage,
    Storage(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rejection {
    Access,
    Interrupted,
    Capacity,
    Protocol,
    Validation,
    Storage,
}

impl<E: Display> Display for Error<E> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::PreApply(s) => write!(f, "pre-apply check failed: {s}"),
            Self::BatchRejected(e) => write!(f, "batch rejected: {e}"),
            Self::Interrupted => f.write_str("sync interrupted by concurrent storage work"),
            Self::Transport(e) => write!(f, "transport error: {e}"),
            Self::Codec(s) => write!(f, "codec error: {s}"),
            Self::InvalidFrame => write!(f, "invalid frame"),
            Self::FrameTooLarge => write!(f, "frame too large"),
            Self::SessionTooLarge { size, max } => {
                write!(f, "sync staging size {size} exceeds {max} bytes")
            }
            Self::Capacity { item, max } => write!(f, "sync {item} exceeds {max}"),
            Self::Validation(s) => write!(f, "validation failed: {s}"),
            Self::Rejected(reason) => write!(f, "peer rejected sync: {reason:?}"),
            Self::UnexpectedMessage => write!(f, "unexpected message"),
            Self::Storage(s) => write!(f, "storage error: {s}"),
        }
    }
}

/// A complete protocol message, possibly carried by several ordered frames.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Message {
    Selection {
        all: bool,
        limits: Config,
    },
    Continue {
        enabled: bool,
        point: Option<ResumePoint>,
    },
    RangeReceipt([u8; 32]),
    Keys {
        #[serde(deserialize_with = "bounded::items::<_, _, MAX_INVENTORY_ENTRIES>")]
        keys: Vec<String>,
        more: bool,
    },
    Manifest {
        #[serde(deserialize_with = "bounded::items::<_, _, MAX_RANGE_KEYS>")]
        entries: Vec<KvManifest>,
        more: bool,
    },
    Heads(#[serde(deserialize_with = "bounded::items::<_, _, MAX_RANGE_KEYS>")] Vec<KvHeads>),
    Changes(#[serde(deserialize_with = "bounded::items::<_, _, MAX_BATCH_ITEMS>")] Vec<KvChanges>),
    Snapshots(
        #[serde(deserialize_with = "bounded::items::<_, _, MAX_BATCH_ITEMS>")] Vec<KvSnapshot>,
    ),
    Staged,
    Applied,
    Recover,
    End,
    Finished,
    Abort(Rejection),
}

pub const WHOLE: u8 = 0;
pub const MORE: u8 = 1;
pub const LAST: u8 = 2;

/// Encodes a message that fits on one frame.
///
/// # Errors
///
/// Returns an error for codec failure or an oversized frame.
pub fn encode_frame(message: &Message, config: Config) -> Result<Vec<u8>, Error<Infallible>> {
    whole_frame(message, config)
}

pub fn whole_frame<E>(message: &Message, config: Config) -> Result<Vec<u8>, Error<E>> {
    let body = encode_message(message)?;
    if body.len() >= config.max_frame_bytes.min(MAX_SYNC_FRAME_BYTES) {
        return Err(Error::FrameTooLarge);
    }
    let mut frame = Vec::with_capacity(body.len() + 1);
    frame.push(WHOLE);
    frame.extend_from_slice(&body);
    Ok(frame)
}

/// Decodes a frame that contains a whole message.
///
/// # Errors
///
/// Returns an error for oversized, incomplete, or malformed frames.
pub fn decode_frame<E>(bytes: &[u8], config: Config) -> Result<Message, Error<E>> {
    if bytes.len() > config.max_frame_bytes.min(MAX_SYNC_FRAME_BYTES) {
        return Err(Error::FrameTooLarge);
    }
    match bytes.split_first() {
        Some((&WHOLE, body)) => decode_message(body),
        _ => Err(Error::InvalidFrame),
    }
}

pub fn encode_message<E>(message: &Message) -> Result<Vec<u8>, Error<E>> {
    postcard::to_allocvec(message).map_err(|error| Error::Codec(error.to_string()))
}

#[allow(
    clippy::map_err_ignore,
    reason = "malformed encodings have one protocol error"
)]
pub fn decode_message<E>(bytes: &[u8]) -> Result<Message, Error<E>> {
    let (message, rest) = postcard::take_from_bytes(bytes).map_err(|_| Error::InvalidFrame)?;
    if !rest.is_empty() {
        return Err(Error::InvalidFrame);
    }
    Ok(message)
}
