use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::EndpointPublicKey;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    Offer,
    Answer,
}

pub fn transcript(
    chain: Uuid,
    sender: EndpointPublicKey,
    recipient: EndpointPublicKey,
    nonce: [u8; 32],
    attempt: Uuid,
    kind: SignalKind,
    sdp: &str,
) -> Vec<u8> {
    let mut transcript = b"of-chain/webrtc-signal\x01".to_vec();
    transcript.extend_from_slice(chain.as_bytes());
    transcript.extend_from_slice(&sender);
    transcript.extend_from_slice(&recipient);
    transcript.extend_from_slice(&nonce);
    transcript.extend_from_slice(attempt.as_bytes());
    transcript.push(u8::from(kind == SignalKind::Answer));
    transcript.extend_from_slice(sdp.as_bytes());
    transcript
}
