mod webrtc;

use std::collections::HashMap;
use std::fmt::{self, Debug, Formatter};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::State;
use axum::http::{StatusCode, header::CACHE_CONTROL};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use ed25519_dalek::Signature;
use tokio::time::timeout;
use uuid::Version;

use super::{MAX_BODY, Nonce, ROUTE, Request, RoomEndpoint, Setup, transcript};
use crate::admission::verifying_key;

const CHALLENGE_TTL: Duration = Duration::from_secs(15);
const MAX_ENTRIES: usize = 4096;

/// In-memory service. Restart invalidates all challenges and presence hints.
#[derive(Clone)]
pub struct Rendezvous {
    state: Arc<Mutex<Rooms>>,
    ttl: Duration,
}

impl Debug for Rendezvous {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rendezvous").finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Rooms {
    webrtc: webrtc::Attempts,
    pending: HashMap<Nonce, (RoomEndpoint, Instant)>,
    presence: HashMap<RoomEndpoint, (Setup, Instant)>,
}

impl Rendezvous {
    /// Creates a service with the supplied presence lifetime (at most five minutes).
    #[must_use]
    pub fn new(ttl: Duration) -> Self {
        Self {
            state: Arc::default(),
            ttl: ttl.min(Duration::from_secs(300)),
        }
    }

    /// Mount at the public rendezvous base URL. Terminate HTTPS before this router.
    pub fn router(self) -> Router {
        Router::new()
            .route(&format!("/{ROUTE}"), post(exchange))
            .route(
                &format!("/{}", super::webrtc::ROUTE),
                post(webrtc::exchange),
            )
            .with_state(self)
    }
}

async fn read_control_body(body: Body, limit: usize) -> Result<Bytes, StatusCode> {
    timeout(Duration::from_secs(5), to_bytes(body, limit))
        .await
        .map_err(|_error| StatusCode::REQUEST_TIMEOUT)?
        .map_err(|_error| StatusCode::PAYLOAD_TOO_LARGE)
}

async fn exchange(State(service): State<Rendezvous>, body: Body) -> Result<Response, StatusCode> {
    let bytes = read_control_body(body, MAX_BODY).await?;
    let request = serde_json::from_slice(&bytes).map_err(|_error| StatusCode::BAD_REQUEST)?;
    let key = match &request {
        Request::Challenge { key } | Request::Register { key, .. } | Request::Lookup { key } => {
            *key
        }
    };
    if key.chain.get_version() != Some(Version::Random) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let public =
        verifying_key(*key.endpoint.as_bytes()).map_err(|_error| StatusCode::BAD_REQUEST)?;
    let mut rooms = service
        .state
        .lock()
        .map_err(|_error| StatusCode::INTERNAL_SERVER_ERROR)?;
    let now = Instant::now();
    match request {
        Request::Challenge { .. } => {
            if rooms.pending.len() >= MAX_ENTRIES {
                rooms.pending.retain(|_, (_, expiry)| *expiry > now);
            }
            if rooms.pending.len() >= MAX_ENTRIES {
                return Err(StatusCode::SERVICE_UNAVAILABLE);
            }
            let mut nonce = [0; 32];
            getrandom::fill(&mut nonce).map_err(|_error| StatusCode::SERVICE_UNAVAILABLE)?;
            rooms.pending.insert(nonce, (key, now + CHALLENGE_TTL));
            drop(rooms);
            Ok(([(CACHE_CONTROL, "no-store")], axum::Json(nonce)).into_response())
        }
        Request::Register {
            nonce,
            setup,
            signature,
            ..
        } => {
            if !setup.valid() {
                return Err(StatusCode::BAD_REQUEST);
            }
            if !rooms
                .pending
                .get(&nonce)
                .is_some_and(|(owner, expiry)| *owner == key && *expiry > now)
            {
                return Err(StatusCode::FORBIDDEN);
            }
            let proof =
                Signature::from_slice(&signature).map_err(|_error| StatusCode::FORBIDDEN)?;
            public
                .verify_strict(&transcript(key, nonce, &setup), &proof)
                .map_err(|_error| StatusCode::FORBIDDEN)?;
            if rooms.presence.len() >= MAX_ENTRIES {
                rooms.presence.retain(|_, (_, expiry)| *expiry > now);
            }
            if rooms.presence.len() >= MAX_ENTRIES && !rooms.presence.contains_key(&key) {
                return Err(StatusCode::SERVICE_UNAVAILABLE);
            }
            rooms.pending.remove(&nonce);
            rooms.presence.insert(key, (setup, now + service.ttl));
            drop(rooms);
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        Request::Lookup { .. } => {
            let setup = rooms
                .presence
                .get(&key)
                .filter(|(_, expiry)| *expiry > now)
                .map(|(setup, _)| setup.clone());
            drop(rooms);
            Ok(([(CACHE_CONTROL, "no-store")], axum::Json(setup)).into_response())
        }
    }
}
