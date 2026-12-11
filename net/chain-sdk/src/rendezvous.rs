//! Transient connection hints. Signed writes prove key possession, not Chain membership.

mod client;
mod service;
mod webrtc;

use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::net::SocketAddr;

use iroh::{EndpointAddr, EndpointId, RelayUrl};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use client::RendezvousClient;
pub use service::Rendezvous;
#[cfg(feature = "webrtc-native")]
pub use webrtc::Descriptions as WebRtcDescriptions;

const ROUTE: &str = "chain-rendezvous/v1";
const MAX_BODY: usize = 4096;
const MAX_ADDRESSES: usize = 16;
type Nonce = [u8; 32];

#[derive(Clone, Copy, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct RoomEndpoint {
    chain: Uuid,
    endpoint: EndpointId,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    ips: Vec<SocketAddr>,
    relays: Vec<RelayUrl>,
}

impl Setup {
    fn valid(&self) -> bool {
        self.ips.len() + self.relays.len() <= MAX_ADDRESSES
            && self.relays.iter().all(|url| {
                matches!(url.scheme(), "http" | "https")
                    && url.host().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
                    && url.path() == "/"
            })
    }

    fn into_addr(self, endpoint: EndpointId) -> EndpointAddr {
        self.relays.into_iter().fold(
            EndpointAddr::from_parts(endpoint, self.ips.into_iter().map(iroh::TransportAddr::Ip)),
            EndpointAddr::with_relay_url,
        )
    }
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Challenge {
        key: RoomEndpoint,
    },
    Register {
        key: RoomEndpoint,
        nonce: Nonce,
        setup: Setup,
        signature: Vec<u8>,
    },
    Lookup {
        key: RoomEndpoint,
    },
}

fn transcript(key: RoomEndpoint, nonce: Nonce, setup: &Setup) -> Vec<u8> {
    let mut bytes = b"of-chain/rendezvous-registration\x01".to_vec();
    bytes.extend_from_slice(key.chain.as_bytes());
    bytes.extend_from_slice(key.endpoint.as_bytes());
    bytes.extend_from_slice(&nonce);
    bytes.extend(serde_json::to_vec(setup).expect("serializable Iroh addresses"));
    bytes
}

/// An unavailable service or a rejected or invalid control message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RendezvousError {
    Conflict,
    Invalid,
    Unavailable,
}

impl Display for RendezvousError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Conflict => f.write_str("a WebRTC rendezvous attempt already exists"),
            Self::Invalid => f.write_str("invalid rendezvous control message or configuration"),
            Self::Unavailable => f.write_str("Chain rendezvous is unavailable"),
        }
    }
}

impl Error for RendezvousError {}
