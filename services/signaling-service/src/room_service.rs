use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc};
use uuid::Uuid;

type Room = HashMap<String, Peer>;
type Rooms = HashMap<String, Room>;
/// Limits on Room state and JSON values, in bytes where applicable.
#[derive(Clone, Copy, Debug)]
pub struct RoomLimits {
    pub rooms: usize,
    pub metadata: usize,
    pub payload: usize,
    pub queue: usize,
}

/// In-memory Room roster and addressed message routing for the v1 JSON protocol.
#[allow(
    missing_debug_implementations,
    reason = "Contains private Room or message data"
)]
pub struct RoomService {
    limits: RoomLimits,
    rooms: Mutex<Rooms>,
}

/// An admitted connection. Dropping it removes it from the roster.
#[allow(
    missing_debug_implementations,
    reason = "Contains private Room or message data"
)]
pub struct RoomPeer<'a> {
    service: &'a RoomService,
    room: String,
    id: String,
    stop: Arc<Notify>,
}

/// A queued JSON event. Keep it in scope until the transport has written `text`.
#[allow(
    missing_debug_implementations,
    reason = "Contains private Room or message data"
)]
pub struct Delivery {
    pub text: String,
    _permit: OwnedSemaphorePermit,
}

struct Peer {
    metadata: Box<RawValue>,
    out: mpsc::Sender<Delivery>,
    budget: Arc<Semaphore>,
    stop: Arc<Notify>,
    closing: bool,
}

impl Peer {
    fn enqueue(&mut self, text: String) -> bool {
        if self.closing {
            return false;
        }
        if let Ok(size) = u32::try_from(text.len())
            && let Ok(permit) = Arc::clone(&self.budget).try_acquire_many_owned(size)
            && self
                .out
                .try_send(Delivery {
                    text,
                    _permit: permit,
                })
                .is_ok()
        {
            return true;
        }
        self.closing = true;
        self.stop.notify_one();
        false
    }
}

#[derive(Deserialize)]
struct Header {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Join {
    room: String,
    metadata: Box<RawValue>,
}

#[derive(Deserialize)]
struct Send<'a> {
    to: String,
    #[serde(borrow)]
    payload: &'a RawValue,
}

#[derive(Serialize)]
struct Entry<'a> {
    id: &'a str,
    metadata: &'a RawValue,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event<'a> {
    Joined {
        id: &'a str,
        peers: Vec<Entry<'a>>,
    },
    PeerJoined {
        peer: Entry<'a>,
    },
    PeerLeft {
        id: &'a str,
    },
    Message {
        from: &'a str,
        payload: &'a RawValue,
    },
    Error {
        code: ErrorCode,
    },
}

impl Event<'_> {
    fn text(&self) -> String {
        serde_json::to_string(self).expect("events contain valid JSON")
    }
}

/// Error codes sent in v1 JSON error events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidJoin,
    Capacity,
    InvalidMessage,
    PayloadTooLarge,
    Unavailable,
    RateLimit,
}

impl ErrorCode {
    #[must_use]
    pub fn text(self) -> String {
        Event::Error { code: self }.text()
    }
}

impl RoomService {
    #[must_use]
    pub fn new(limits: RoomLimits) -> Self {
        Self {
            limits,
            rooms: Mutex::new(HashMap::new()),
        }
    }

    /// Admit a connection from its first JSON message and queue its initial roster.
    ///
    /// # Errors
    /// Returns `InvalidJoin` for invalid input or `Capacity` when the Room or roster cannot fit.
    pub fn join(&self, text: &str) -> Result<(RoomPeer<'_>, mpsc::Receiver<Delivery>), ErrorCode> {
        let header =
            serde_json::from_str::<Header>(text).map_err(|_parse| ErrorCode::InvalidJoin)?;
        if header.kind != "join" {
            return Err(ErrorCode::InvalidJoin);
        }
        let join = serde_json::from_str::<Join>(text).map_err(|_parse| ErrorCode::InvalidJoin)?;
        if join.room.len() != 64
            || !join
                .room
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || !join.metadata.get().starts_with('{')
            || join.metadata.get().len() > self.limits.metadata
        {
            return Err(ErrorCode::InvalidJoin);
        }
        let id = Uuid::now_v7().to_string();
        let (out, inbox) = mpsc::channel(64);
        let stop = Arc::new(Notify::new());
        if !self.admit(
            &join.room,
            &id,
            Peer {
                metadata: join.metadata,
                out,
                budget: Arc::new(Semaphore::new(self.limits.queue)),
                stop: Arc::clone(&stop),
                closing: false,
            },
        ) {
            return Err(ErrorCode::Capacity);
        }
        Ok((
            RoomPeer {
                service: self,
                room: join.room,
                id,
                stop,
            },
            inbox,
        ))
    }

    fn admit(&self, room_id: &str, id: &str, mut peer: Peer) -> bool {
        let mut rooms = self.rooms.lock().expect("room lock is not poisoned");
        if !rooms.contains_key(room_id) && rooms.len() >= self.limits.rooms {
            return false;
        }
        let peers = rooms
            .get(room_id)
            .into_iter()
            .flatten()
            .map(|(id, peer)| Entry {
                id,
                metadata: &peer.metadata,
            })
            .collect();
        if !peer.enqueue(Event::Joined { id, peers }.text()) {
            return false;
        }
        let event = Event::PeerJoined {
            peer: Entry {
                id,
                metadata: &peer.metadata,
            },
        }
        .text();
        let room = rooms.entry(room_id.to_owned()).or_default();
        for other in room.values_mut() {
            other.enqueue(event.clone());
        }
        room.insert(id.to_owned(), peer);
        drop(rooms);
        true
    }

    fn leave(&self, room_id: &str, id: &str) {
        let mut rooms = self.rooms.lock().expect("room lock is not poisoned");
        {
            let room = rooms.get_mut(room_id).expect("joined room exists");
            room.remove(id);
            if !room.is_empty() {
                let event = Event::PeerLeft { id }.text();
                for peer in room.values_mut() {
                    peer.enqueue(event.clone());
                }
                return;
            }
        }
        rooms.remove(room_id);
    }

    fn route(&self, room_id: &str, id: &str, text: &str) -> Result<(), ErrorCode> {
        let Ok(header) = serde_json::from_str::<Header>(text) else {
            return Err(ErrorCode::InvalidMessage);
        };
        if header.kind != "send" {
            return Err(ErrorCode::InvalidMessage);
        }
        let Ok(send) = serde_json::from_str::<Send>(text) else {
            return Err(ErrorCode::InvalidMessage);
        };
        if send.payload.get().len() > self.limits.payload {
            return Err(ErrorCode::PayloadTooLarge);
        }
        let mut rooms = self.rooms.lock().expect("room lock is not poisoned");
        let delivered = send.to != id
            && rooms
                .get_mut(room_id)
                .expect("joined room exists")
                .get_mut(&send.to)
                .is_some_and(|peer| {
                    peer.enqueue(
                        Event::Message {
                            from: id,
                            payload: send.payload,
                        }
                        .text(),
                    )
                });
        drop(rooms);
        if delivered {
            Ok(())
        } else {
            Err(ErrorCode::Unavailable)
        }
    }
}

impl RoomPeer<'_> {
    /// Route one JSON message to an available peer in the same Room.
    ///
    /// # Errors
    /// Returns an error for invalid input, an oversized payload, or an unavailable peer.
    pub fn send(&self, text: &str) -> Result<(), ErrorCode> {
        self.service.route(&self.room, &self.id, text)
    }

    /// Wait until this connection's outbound queue can no longer accept events.
    pub async fn closed(&self) {
        self.stop.notified().await;
    }
}

impl Drop for RoomPeer<'_> {
    fn drop(&mut self) {
        self.service.leave(&self.room, &self.id);
    }
}
