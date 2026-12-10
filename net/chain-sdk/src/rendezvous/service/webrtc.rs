use std::collections::HashMap;
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::Body;
use axum::extract::State;
use axum::http::{StatusCode, header::CACHE_CONTROL};
use axum::response::{IntoResponse, Response};
use ed25519_dalek::Signature;
use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use uuid::{Uuid, Version};

use super::{Rendezvous, read_control_body};
use crate::admission::verifying_key;
use crate::rendezvous::{Nonce, RoomEndpoint};

pub const ROUTE: &str = "/chain-rendezvous/webrtc/v1";
const MAX_BODY: usize = 64 * 1024;
const MAX_SDP: usize = 16 * 1024;
const MAX_ATTEMPTS: usize = 256;
const ATTEMPT_TTL: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub struct Pair {
    chain: Uuid,
    offerer: EndpointId,
    answerer: EndpointId,
}

impl Pair {
    fn validate(self) -> Result<Self, StatusCode> {
        if self.chain.get_version() != Some(Version::Random)
            || self.offerer.as_bytes() >= self.answerer.as_bytes()
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        Ok(self)
    }
}

#[derive(Clone, Serialize)]
pub struct Descriptions {
    attempt: Uuid,
    offer: String,
    answer: Option<String>,
}

pub type Attempts = HashMap<Pair, (Descriptions, Instant)>;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Offer,
    Answer,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Control {
    Publish {
        key: RoomEndpoint,
        recipient: EndpointId,
        nonce: Nonce,
        attempt: Uuid,
        kind: Kind,
        sdp: String,
        signature: Vec<u8>,
    },
    Lookup {
        chain: Uuid,
        offerer: EndpointId,
        answerer: EndpointId,
    },
}

pub async fn exchange(
    State(service): State<Rendezvous>,
    body: Body,
) -> Result<Response, StatusCode> {
    let bytes = read_control_body(body, MAX_BODY).await?;
    let control = serde_json::from_slice(&bytes).map_err(|_error| StatusCode::BAD_REQUEST)?;
    let mut rooms = service
        .state
        .lock()
        .map_err(|_error| StatusCode::INTERNAL_SERVER_ERROR)?;
    let now = Instant::now();
    match control {
        Control::Lookup {
            chain,
            offerer,
            answerer,
        } => {
            let pair = Pair {
                chain,
                offerer,
                answerer,
            }
            .validate()?;
            let response = rooms
                .webrtc
                .get(&pair)
                .filter(|(_, expiry)| *expiry > now)
                .map(|(descriptions, _)| descriptions.clone());
            drop(rooms);
            Ok(([(CACHE_CONTROL, "no-store")], Json(response)).into_response())
        }
        Control::Publish {
            key,
            recipient,
            nonce,
            attempt,
            kind,
            sdp,
            signature,
        } => {
            let (offerer, answerer, tag) = match kind {
                Kind::Offer => (key.endpoint, recipient, 0),
                Kind::Answer => (recipient, key.endpoint, 1),
            };
            let pair = Pair {
                chain: key.chain,
                offerer,
                answerer,
            }
            .validate()?;
            if sdp.len() > MAX_SDP
                || !sdp.starts_with("v=0\r\n")
                || attempt.get_version() != Some(Version::Random)
            {
                return Err(StatusCode::BAD_REQUEST);
            }
            if !rooms
                .pending
                .get(&nonce)
                .is_some_and(|(owner, expiry)| *owner == key && *expiry > now)
            {
                return Err(StatusCode::FORBIDDEN);
            }
            let public =
                verifying_key(*key.endpoint.as_bytes()).map_err(|_error| StatusCode::FORBIDDEN)?;
            let proof =
                Signature::from_slice(&signature).map_err(|_error| StatusCode::FORBIDDEN)?;
            let mut transcript = b"of-chain/webrtc-signal\x01".to_vec();
            transcript.extend_from_slice(key.chain.as_bytes());
            transcript.extend_from_slice(key.endpoint.as_bytes());
            transcript.extend_from_slice(recipient.as_bytes());
            transcript.extend_from_slice(&nonce);
            transcript.extend_from_slice(attempt.as_bytes());
            transcript.push(tag);
            transcript.extend_from_slice(sdp.as_bytes());
            public
                .verify_strict(&transcript, &proof)
                .map_err(|_error| StatusCode::FORBIDDEN)?;

            store(
                &mut rooms.webrtc,
                now,
                now + service.ttl.min(ATTEMPT_TTL),
                pair,
                attempt,
                kind,
                sdp,
            )?;
            rooms.pending.remove(&nonce);
            drop(rooms);
            Ok(StatusCode::NO_CONTENT.into_response())
        }
    }
}

fn store(
    attempts: &mut Attempts,
    now: Instant,
    offer_expiry: Instant,
    pair: Pair,
    attempt: Uuid,
    kind: Kind,
    sdp: String,
) -> Result<(), StatusCode> {
    match kind {
        Kind::Offer => {
            attempts.retain(|_, (_, expiry)| *expiry > now);
            if attempts.contains_key(&pair) {
                return Err(StatusCode::CONFLICT);
            }
            if attempts.len() >= MAX_ATTEMPTS {
                return Err(StatusCode::SERVICE_UNAVAILABLE);
            }
            attempts.insert(
                pair,
                (
                    Descriptions {
                        attempt,
                        offer: sdp,
                        answer: None,
                    },
                    offer_expiry,
                ),
            );
        }
        Kind::Answer => {
            let (descriptions, _) = attempts
                .get_mut(&pair)
                .filter(|(descriptions, expiry)| {
                    *expiry > now
                        && descriptions.attempt == attempt
                        && descriptions.answer.is_none()
                })
                .ok_or(StatusCode::CONFLICT)?;
            descriptions.answer = Some(sdp);
        }
    }
    Ok(())
}
