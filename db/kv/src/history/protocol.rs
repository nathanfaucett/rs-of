use core::{
    convert::Infallible,
    fmt::{self, Display},
};
use kv_store::DocumentChangeKey;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvSnapshot {
    pub key: DocumentChangeKey,
    pub payload: Vec<u8>,
}
pub const VERSION: u8 = 5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvManifest {
    pub id: Vec<u8>,
    pub head_digest: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvInventory {
    /// Consecutive records for one ID are fragments of its inventory.
    pub id: Vec<u8>,
    pub hashes: Vec<[u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvChange {
    pub hash: [u8; 32],
    pub deps: Vec<[u8; 32]>,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvChanges {
    pub id: Vec<u8>,
    pub changes: Vec<KvChange>,
}

pub trait SyncTransport {
    type Error;

    fn receive(
        &mut self,
    ) -> impl Future<Output = Result<Vec<u8>, Self::Error>> + platform::MaybeSend;
    /// Checks owner-specific constraints after protocol bounds have been enforced.
    ///
    /// # Errors
    ///
    /// Returns the owner's validation error if the message is not allowed.
    fn validate_message(&self, _message: &Message) -> Result<(), Self::Error> {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(
    clippy::struct_field_names,
    reason = "the public protocol configuration uses consistent max-prefixed names"
)]
pub struct Config {
    pub max_frame_bytes: usize,
    pub max_snapshots_per_batch: usize,
    /// Cumulative received wire bytes and decoded protocol allocations.
    pub max_session_bytes: usize,
    /// Maximum cumulative encoded bytes in one received directional inventory.
    pub max_inventory_bytes: usize,
    /// Maximum distinct documents retained per directional comparison.
    pub max_inventory_entries: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_frame_bytes: 8 * 1024 * 1024,
            max_snapshots_per_batch: 128,
            max_session_bytes: 256 * 1024 * 1024,
            max_inventory_bytes: 64 * 1024 * 1024,
            max_inventory_entries: 65_536,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error<E> {
    /// Caller authorization/cancellation check failed before the batch began.
    PreApply(String),
    Transport(E),
    Codec(String),
    InvalidFrame,
    FrameTooLarge,
    SessionTooLarge {
        size: usize,
        max: usize,
    },
    UnsupportedVersion(u8),
    UnexpectedMessage,
    Storage(String),
}

impl<E: Display> Display for Error<E> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::PreApply(s) => write!(f, "pre-apply check failed: {s}"),
            Self::Transport(e) => write!(f, "transport error: {e}"),
            Self::Codec(s) => write!(f, "codec error: {s}"),
            Self::InvalidFrame => write!(f, "invalid frame"),
            Self::FrameTooLarge => write!(f, "frame too large"),
            Self::SessionTooLarge { size, max } => {
                write!(f, "sync session size {size} exceeds {max} bytes")
            }
            Self::UnsupportedVersion(v) => write!(f, "unsupported version: {v}"),
            Self::UnexpectedMessage => write!(f, "unexpected message"),
            Self::Storage(s) => write!(f, "storage error: {s}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Message {
    Hello {
        version: u8,
    },

    /// None is broad comparison; Some selects the union of both peers' logical keys.
    Selection(Option<Vec<String>>),
    Manifest(Vec<KvManifest>),
    Inventory(Vec<KvInventory>),
    Changes(Vec<KvChanges>),
    Snapshots(Vec<KvSnapshot>),
    Applied,
    Recover,
    End,
    Finished,
    Abort,
}

/// Encodes one bounded protocol frame.
///
/// # Errors
///
/// Returns an error for codec failure or an oversized frame.
pub fn encode_frame(message: &Message, config: Config) -> Result<Vec<u8>, Error<Infallible>> {
    let bytes = postcard::to_allocvec(message).map_err(|error| Error::Codec(error.to_string()))?;
    if bytes.len() > config.max_frame_bytes {
        return Err(Error::FrameTooLarge);
    }
    Ok(bytes)
}

/// Decodes and validates one protocol frame.
///
/// # Errors
///
/// Returns an error for an oversized or malformed frame.
#[allow(
    clippy::map_err_ignore,
    reason = "all postcard and document-ID decoding failures map to InvalidFrame"
)]
pub fn decode_frame<E>(bytes: &[u8], config: Config) -> Result<Message, Error<E>> {
    if bytes.len() > config.max_frame_bytes {
        return Err(Error::FrameTooLarge);
    }
    let (message, rest) = postcard::take_from_bytes(bytes).map_err(|_| Error::InvalidFrame)?;
    if !rest.is_empty() {
        return Err(Error::InvalidFrame);
    }
    if let Message::Snapshots(snapshots) = &message {
        if snapshots.len() > config.max_snapshots_per_batch {
            return Err(Error::FrameTooLarge);
        }
        for snapshot in snapshots {
            kv_store::decode_document_id(&snapshot.key.id).map_err(|_| Error::InvalidFrame)?;
        }
    }
    match &message {
        Message::Selection(Some(keys)) if keys.len() > config.max_inventory_entries => {
            return Err(Error::FrameTooLarge);
        }
        Message::Inventory(items) => {
            if items.len() > config.max_snapshots_per_batch {
                return Err(Error::FrameTooLarge);
            }
            for item in items {
                kv_store::decode_document_id(&item.id).map_err(|_| Error::InvalidFrame)?;
            }
        }
        Message::Manifest(items) => {
            if items.len() > config.max_snapshots_per_batch {
                return Err(Error::FrameTooLarge);
            }
            for item in items {
                kv_store::decode_document_id(&item.id).map_err(|_| Error::InvalidFrame)?;
            }
        }
        Message::Changes(items) => {
            if items.len() > config.max_snapshots_per_batch {
                return Err(Error::FrameTooLarge);
            }
            for item in items {
                kv_store::decode_document_id(&item.id).map_err(|_| Error::InvalidFrame)?;
            }
        }
        _ => {}
    }
    if let Message::Hello { version } = message {
        if version != VERSION {
            return Err(Error::UnsupportedVersion(version));
        }
        return Ok(Message::Hello { version });
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_round_trip_and_frame_limit() {
        let config = Config::default();
        let frame = encode_frame(&Message::Hello { version: VERSION }, config).unwrap();
        assert_eq!(
            decode_frame::<()>(frame.as_slice(), config),
            Ok(Message::Hello { version: VERSION })
        );
        assert_eq!(
            decode_frame::<()>(
                &frame,
                Config {
                    max_frame_bytes: 1,
                    ..config
                }
            ),
            Err(Error::FrameTooLarge)
        );
    }

    #[test]
    fn snapshot_wire_type_round_trips_and_requires_valid_document_ids() {
        let id = kv_store::encode_document_id(
            "wire-key",
            uuid::Uuid::from_u128((1 << 80) | (7 << 76) | (2 << 62)),
        );
        let snapshot = KvSnapshot {
            key: DocumentChangeKey::new_snapshot(id, [7; 32]),
            payload: vec![1, 2, 3],
        };
        let message = Message::Snapshots(vec![snapshot]);
        let frame = encode_frame(&message, Config::default()).unwrap();
        assert_eq!(decode_frame::<()>(&frame, Config::default()), Ok(message));

        let invalid = Message::Snapshots(vec![KvSnapshot {
            key: DocumentChangeKey::new_snapshot(vec![0], [7; 32]),
            payload: vec![],
        }]);
        let frame = postcard::to_allocvec(&invalid).unwrap();
        assert_eq!(
            decode_frame::<()>(&frame, Config::default()),
            Err(Error::InvalidFrame)
        );
    }

    #[test]
    fn rejects_unknown_protocol_version() {
        let frame = postcard::to_allocvec(&Message::Hello {
            version: VERSION + 1,
        })
        .unwrap();
        assert_eq!(
            decode_frame::<()>(&frame, Config::default()),
            Err(Error::UnsupportedVersion(VERSION + 1))
        );
    }
}
