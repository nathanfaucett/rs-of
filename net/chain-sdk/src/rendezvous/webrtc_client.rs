use iroh::EndpointId;
use uuid::{Uuid, Version};

use super::{MAX_BODY, Nonce, ROUTE, RendezvousClient, RendezvousError, Request, RoomEndpoint};
use crate::rendezvous::WebRtcDescriptions;
use crate::rendezvous::webrtc::{
    Control, MAX_BODY as SIGNAL_BODY, ROUTE as SIGNAL_ROUTE, valid_sdp,
};
use crate::webrtc::SignalKind;
use crate::{ChainPeer, EndpointPublicKey};

impl RendezvousClient {
    /// Reads the current setup hint for an independently approved Endpoint.
    ///
    /// # Errors
    /// Rejects an inactive approval, malformed hint, or unavailable rendezvous.
    pub async fn lookup_webrtc(
        &self,
        peer: &ChainPeer,
        remote: EndpointPublicKey,
    ) -> Result<Option<WebRtcDescriptions>, RendezvousError> {
        if !peer.is_approved(remote) {
            return Err(RendezvousError::Invalid);
        }
        let (local, remote) = endpoint_pair(peer, remote)?;
        let (offerer, answerer) = if local.as_bytes() < remote.as_bytes() {
            (local, remote)
        } else {
            (remote, local)
        };
        let hint: Option<WebRtcDescriptions> = self
            .json(
                SIGNAL_ROUTE,
                SIGNAL_BODY,
                Control::Lookup {
                    chain: peer.chain(),
                    offerer,
                    answerer,
                },
            )
            .await?;
        if hint.as_ref().is_some_and(|hint| {
            hint.attempt.get_version() != Some(Version::Random)
                || !valid_sdp(&hint.offer)
                || hint
                    .answer
                    .as_ref()
                    .is_some_and(|answer| !valid_sdp(answer))
        }) {
            return Err(RendezvousError::Invalid);
        }
        Ok(hint)
    }

    /// Publishes the exact local description for one attempt. The lower key offers.
    ///
    /// # Errors
    /// Rejects invalid scope, a conflicting live attempt, or a failed HTTP exchange.
    pub async fn publish_webrtc(
        &self,
        peer: &ChainPeer,
        remote: EndpointPublicKey,
        attempt: Uuid,
        sdp: String,
    ) -> Result<(), RendezvousError> {
        if !peer.is_approved(remote)
            || !valid_sdp(&sdp)
            || attempt.get_version() != Some(Version::Random)
        {
            return Err(RendezvousError::Invalid);
        }
        let (endpoint, recipient) = endpoint_pair(peer, remote)?;
        let key = RoomEndpoint {
            chain: peer.chain(),
            endpoint,
        };
        let kind = if endpoint.as_bytes() < recipient.as_bytes() {
            SignalKind::Offer
        } else {
            SignalKind::Answer
        };
        let nonce: Nonce = self
            .json(ROUTE, MAX_BODY, Request::Challenge { key })
            .await?;
        let signature = peer
            .sign_webrtc_signal(remote, nonce, attempt, kind, &sdp)
            .map_err(|_error| RendezvousError::Invalid)?
            .to_vec();
        let response = self
            .request(
                SIGNAL_ROUTE,
                SIGNAL_BODY,
                Control::Publish {
                    key,
                    recipient,
                    nonce,
                    attempt,
                    kind,
                    sdp,
                    signature,
                },
            )
            .await?;
        if response.status() != reqwest::StatusCode::NO_CONTENT {
            return Err(RendezvousError::Invalid);
        }
        Ok(())
    }
}

fn endpoint_pair(
    peer: &ChainPeer,
    remote: EndpointPublicKey,
) -> Result<(EndpointId, EndpointId), RendezvousError> {
    let local =
        EndpointId::from_bytes(&peer.public_key()).map_err(|_error| RendezvousError::Invalid)?;
    let remote = EndpointId::from_bytes(&remote).map_err(|_error| RendezvousError::Invalid)?;
    Ok((local, remote))
}
