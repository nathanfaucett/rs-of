use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::{io, sync::Arc, time::Duration};

use axum::Router;
use axum::extract::{
    ConnectInfo, State, WebSocketUpgrade,
    ws::{Message, Utf8Bytes, WebSocket},
};
use axum::http::{Extensions, HeaderMap, StatusCode, header::WWW_AUTHENTICATE};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::SinkExt;
use tokio::sync::{Semaphore, mpsc};
use tokio::time::{Instant, sleep_until, timeout, timeout_at};

use signaling_service::{Delivery, ErrorCode, RoomPeer, RoomService};

use crate::clients::{Clients, client_address};
use crate::config::Config;

struct RouterState {
    connections: Arc<Semaphore>,
    clients: Arc<Clients>,
    rooms: RoomService,
    config: Config,
}

/// Build the signaling router with its own in-memory Rooms and environment limits.
///
/// Serve it with `ConnectInfo<SocketAddr>`. Without it, all clients share one client limit.
///
/// # Errors
/// Returns an error if a signaling limit is invalid.
pub fn router() -> io::Result<Router> {
    let config = Config::load()?;
    let state = RouterState {
        connections: Arc::new(Semaphore::new(config.connections)),
        clients: Clients::new(config.connections_per_client),
        rooms: RoomService::new(config.room_limits),
        config,
    };
    Ok(Router::new()
        .route("/v1/ws", get(upgrade))
        .with_state(Arc::new(state)))
}

async fn upgrade(
    State(server): State<Arc<RouterState>>,
    headers: HeaderMap,
    extensions: Extensions,
    ws: WebSocketUpgrade,
) -> Response {
    if server
        .config
        .credentials
        .as_ref()
        .is_some_and(|credentials| !credentials.matches(&headers))
    {
        return (
            StatusCode::UNAUTHORIZED,
            [(
                WWW_AUTHENTICATE,
                "Basic realm=\"signaling\", charset=\"UTF-8\"",
            )],
        )
            .into_response();
    }
    let peer = extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |info| info.0.ip());
    let client = client_address(peer, &headers, &server.config.trusted_proxies);
    let Some(client_slot) = server.clients.admit(client) else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let Ok(slot) = Arc::clone(&server.connections).try_acquire_owned() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    ws.max_frame_size(server.config.frame)
        .max_message_size(server.config.frame)
        .read_buffer_size(server.config.frame.min(4096))
        .write_buffer_size(0)
        // Allow the largest queued event, its frame header, and one control reply.
        .max_write_buffer_size(server.config.room_limits.queue + 10 + 127)
        .on_upgrade(move |socket| async move {
            let _slots = (client_slot, slot);
            session(socket, &server).await;
        })
}

async fn first_message(socket: &mut WebSocket) -> Option<Utf8Bytes> {
    loop {
        match socket.recv().await?.ok()? {
            Message::Text(text) => return Some(text),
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

async fn session(mut socket: WebSocket, server: &RouterState) {
    let config = &server.config;
    let join_deadline = Instant::now() + config.join_timeout;
    let Ok(Some(text)) = timeout_at(join_deadline, first_message(&mut socket)).await else {
        return;
    };
    let (peer, mut inbox) = match server.rooms.join(&text) {
        Ok(joined) => joined,
        Err(code) => {
            let deadline = if code == ErrorCode::InvalidJoin {
                join_deadline
            } else {
                Instant::now() + config.heartbeat
            };
            let _ = timeout_at(deadline, socket.send(error_message(code))).await;
            return;
        }
    };
    tokio::select! {
        biased;
        () = peer.closed() => {},
        () = joined(&mut socket, config, &peer, &mut inbox) => {},
    }
}

fn error_message(code: ErrorCode) -> Message {
    Message::Text(code.text().into())
}

async fn joined(
    socket: &mut WebSocket,
    config: &Config,
    peer: &RoomPeer<'_>,
    inbox: &mut mpsc::Receiver<Delivery>,
) {
    let mut deadline = Instant::now() + config.heartbeat;
    let mut ping = 0_u64;
    let mut awaiting_pong = false;
    let mut window = Instant::now();
    let mut count = 0;
    loop {
        let message = tokio::select! {
            () = sleep_until(deadline) => {
                if awaiting_pong { return; }
                ping = ping.wrapping_add(1);
                awaiting_pong = true;
                deadline = Instant::now() + config.heartbeat;
                Message::Ping(ping.to_be_bytes().to_vec().into())
            }
            Some(delivery) = inbox.recv() => {
                if !matches!(timeout(config.heartbeat, socket.send(Message::Text(delivery.text.into()))).await, Ok(Ok(()))) {
                    return;
                }
                continue;
            }
            input = socket.recv() => match input {
                Some(Ok(Message::Text(text))) => {
                    let now = Instant::now();
                    if now.duration_since(window) >= Duration::from_secs(1) {
                        window = now;
                        count = 0;
                    }
                    if count >= config.sends {
                        let _ = timeout(config.heartbeat, socket.send(error_message(ErrorCode::RateLimit))).await;
                        return;
                    }
                    count += 1;
                    let Err(code) = peer.send(&text) else { continue; };
                    error_message(code)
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
        if !matches!(
            timeout(config.heartbeat, socket.send(message)).await,
            Ok(Ok(()))
        ) {
            return;
        }
    }
}
