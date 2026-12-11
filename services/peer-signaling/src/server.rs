use std::collections::HashMap;
use std::io::Result;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{
    State, WebSocketUpgrade,
    ws::{Message, WebSocket},
};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::SinkExt;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use tokio::net::TcpListener;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::time::{Instant, sleep_until, timeout};
use uuid::Uuid;

use crate::config::Config;

type Room = HashMap<String, Peer>;
type Rooms = HashMap<String, Room>;
type Packet = (String, OwnedSemaphorePermit);

struct Server {
    connections: Arc<Semaphore>,
    config: Config,
    rooms: Mutex<Rooms>,
}

struct Peer {
    metadata: Box<RawValue>,
    out: mpsc::Sender<Packet>,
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
            && self.out.try_send((text, permit)).is_ok()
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
        code: &'static str,
    },
}

impl Event<'_> {
    fn text(&self) -> String {
        serde_json::to_string(self).expect("events contain valid JSON")
    }
}

pub async fn run() -> Result<()> {
    let config = Config::load()?;
    let listener = TcpListener::bind(config.bind).await?;
    println!("listening on {}", listener.local_addr()?);
    let server = Arc::new(Server {
        connections: Arc::new(Semaphore::new(config.connections)),
        config,
        rooms: Mutex::new(HashMap::new()),
    });
    axum::serve(
        listener,
        Router::new()
            .route("/v1/ws", get(upgrade))
            .with_state(server),
    )
    .await
}

async fn upgrade(State(server): State<Arc<Server>>, ws: WebSocketUpgrade) -> Response {
    let Ok(slot) = Arc::clone(&server.connections).try_acquire_owned() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    ws.max_frame_size(server.config.frame)
        .max_message_size(server.config.frame)
        .read_buffer_size(server.config.frame.min(4096))
        .write_buffer_size(0)
        // Allow the largest queued event, its frame header, and one control reply.
        .max_write_buffer_size(server.config.queue + 10 + 127)
        .on_upgrade(move |socket| async move {
            let _slot = slot;
            session(socket, &server).await;
        })
}

async fn initial_join(socket: &mut WebSocket, config: &Config) -> Option<Join> {
    loop {
        match socket.recv().await?.ok()? {
            Message::Text(text) => {
                let join = serde_json::from_str::<Header>(&text)
                    .ok()
                    .filter(|header| header.kind == "join")
                    .and_then(|_| serde_json::from_str::<Join>(&text).ok());
                if let Some(join) = join
                    && join.room.len() == 64
                    && join
                        .room
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                    && join.metadata.get().starts_with('{')
                    && join.metadata.get().len() <= config.metadata
                {
                    return Some(join);
                }
                let _ = socket
                    .send(Message::Text(
                        Event::Error {
                            code: "invalid_join",
                        }
                        .text()
                        .into(),
                    ))
                    .await;
                return None;
            }
            Message::Ping(_) => socket.flush().await.ok()?,
            Message::Pong(_) => {}
            Message::Close(_) => {
                let _ = socket.flush().await;
                return None;
            }
            Message::Binary(_) => return None,
        }
    }
}

impl Server {
    fn admit(&self, room_id: &str, id: &str, mut peer: Peer) -> bool {
        let mut rooms = self.rooms.lock().expect("room lock is not poisoned");
        if !rooms.contains_key(room_id) && rooms.len() >= self.config.rooms {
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
        let room = rooms.get_mut(room_id).expect("joined room exists");
        room.remove(id);
        if room.is_empty() {
            rooms.remove(room_id);
        } else {
            let event = Event::PeerLeft { id }.text();
            for peer in room.values_mut() {
                peer.enqueue(event.clone());
            }
        }
        drop(rooms);
    }

    fn route(&self, room_id: &str, id: &str, text: &str) -> Option<&'static str> {
        let Ok(header) = serde_json::from_str::<Header>(text) else {
            return Some("invalid_message");
        };
        if header.kind != "send" {
            return Some("invalid_message");
        }
        let Ok(send) = serde_json::from_str::<Send>(text) else {
            return Some("invalid_message");
        };
        if send.payload.get().len() > self.config.payload {
            return Some("payload_too_large");
        }
        let mut rooms = self.rooms.lock().expect("room lock is not poisoned");
        let room = rooms.get_mut(room_id).expect("joined room exists");
        let delivered = send.to != id
            && room.get_mut(&send.to).is_some_and(|peer| {
                peer.enqueue(
                    Event::Message {
                        from: id,
                        payload: send.payload,
                    }
                    .text(),
                )
            });
        drop(rooms);
        (!delivered).then_some("unavailable")
    }
}

async fn session(mut socket: WebSocket, server: &Server) {
    let config = &server.config;
    let Ok(Some(join)) = timeout(config.join_timeout, initial_join(&mut socket, config)).await
    else {
        return;
    };
    let id = Uuid::now_v7().to_string();
    let (out, mut inbox) = mpsc::channel(64);
    let stop = Arc::new(Notify::new());
    let peer = Peer {
        metadata: join.metadata,
        out,
        budget: Arc::new(Semaphore::new(config.queue)),
        stop: Arc::clone(&stop),
        closing: false,
    };
    if !server.admit(&join.room, &id, peer) {
        let _ = timeout(
            config.heartbeat,
            socket.send(Message::Text(
                Event::Error { code: "capacity" }.text().into(),
            )),
        )
        .await;
        return;
    }
    tokio::select! {
        biased;
        () = stop.notified() => {},
        () = joined(&mut socket, server, &join.room, &id, &mut inbox) => {},
    }
    server.leave(&join.room, &id);
}

async fn joined(
    socket: &mut WebSocket,
    server: &Server,
    room: &str,
    id: &str,
    inbox: &mut mpsc::Receiver<Packet>,
) {
    let config = &server.config;
    let mut deadline = Instant::now() + config.heartbeat;
    let mut ping = 0_u64;
    let mut awaiting_pong = false;
    let mut window = Instant::now();
    let mut count = 0;
    loop {
        let output = tokio::select! {
            () = sleep_until(deadline) => {
                if awaiting_pong { return; }
                ping = ping.wrapping_add(1);
                awaiting_pong = true;
                deadline = Instant::now() + config.heartbeat;
                (Message::Ping(ping.to_be_bytes().to_vec().into()), None)
            }
            Some((text, permit)) = inbox.recv() => (Message::Text(text.into()), Some(permit)),
            input = socket.recv() => match input {
                Some(Ok(Message::Text(text))) => {
                    let now = Instant::now();
                    if now.duration_since(window) >= Duration::from_secs(1) {
                        window = now;
                        count = 0;
                    }
                    if count >= config.sends {
                        let _ = timeout(config.heartbeat, socket.send(Message::Text(Event::Error { code: "rate_limit" }.text().into()))).await;
                        return;
                    }
                    count += 1;
                    let Some(code) = server.route(room, id, &text) else { continue; };
                    (Message::Text(Event::Error { code }.text().into()), None)
                }
                Some(Ok(Message::Pong(bytes))) => {
                    if awaiting_pong && bytes.as_ref() == ping.to_be_bytes() {
                        awaiting_pong = false;
                    }
                    continue;
                }
                Some(Ok(Message::Ping(_))) => {
                    if !matches!(timeout(config.heartbeat, socket.flush()).await, Ok(Ok(()))) {
                        return;
                    }
                    continue;
                }
                Some(Ok(Message::Close(_))) => {
                    let _ = timeout(config.heartbeat, socket.flush()).await;
                    return;
                }
                _ => return,
            }
        };
        let (message, _permit) = output;
        if !matches!(
            timeout(config.heartbeat, socket.send(message)).await,
            Ok(Ok(()))
        ) {
            return;
        }
    }
}
