use std::fmt::{self, Debug, Formatter};

use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{Nonce, RoomEndpoint};
use crate::webrtc_signal::SignalKind as Kind;

pub const ROUTE: &str = "chain-rendezvous/webrtc/v1";
pub const MAX_BODY: usize = 64 * 1024;

pub fn valid_sdp(sdp: &str) -> bool {
    sdp.len() <= 16 * 1024 && sdp.starts_with("v=0\r\n")
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Descriptions {
    pub attempt: Uuid,
    pub offer: String,
    pub answer: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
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

impl Debug for Descriptions {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("Descriptions")
            .field("attempt", &self.attempt)
            .finish_non_exhaustive()
    }
}
