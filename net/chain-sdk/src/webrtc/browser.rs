use std::fmt::{self, Debug, Formatter};
use std::io::{self, ErrorKind};
use std::time::Duration;

use js_sys::{Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

use super::{DataChannel, MAX_FRAGMENT, WebRtcTransport, queue_messages};
use crate::{ChainError, ChainPeer, EndpointPublicKey, Uuid};

const SETUP_TIMEOUT: Duration = Duration::from_secs(15);

#[wasm_bindgen(module = "/src/webrtc/browser.js")]
extern "C" {
    type BrowserChannel;
    #[wasm_bindgen(constructor, catch)]
    fn new(
        ice: &JsValue,
        fragment_limit: usize,
        queue_limit: usize,
    ) -> Result<BrowserChannel, JsValue>;
    #[wasm_bindgen(method)]
    fn gather(this: &BrowserChannel, offer: Option<String>) -> Promise;
    #[wasm_bindgen(method)]
    fn connect(this: &BrowserChannel, answer: Option<String>) -> Promise;
    #[wasm_bindgen(method, js_name = localDescription)]
    fn local_description(this: &BrowserChannel) -> Option<String>;
    #[wasm_bindgen(method, js_name = remoteDescription)]
    fn remote_description(this: &BrowserChannel) -> Option<String>;
    #[wasm_bindgen(method)]
    fn send(this: &BrowserChannel, bytes: Uint8Array) -> Promise;
    #[wasm_bindgen(method)]
    fn receive(this: &BrowserChannel) -> Promise;
    #[wasm_bindgen(method)]
    fn close(this: &BrowserChannel);
}

struct Channel(BrowserChannel);

impl Drop for Channel {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl DataChannel for Channel {
    async fn send_message(&mut self, message: &[u8]) -> io::Result<()> {
        JsFuture::from(self.0.send(Uint8Array::from(message)))
            .await
            .map_err(js_error)?;
        Ok(())
    }

    async fn receive_message(&mut self) -> io::Result<Vec<u8>> {
        let value = JsFuture::from(self.0.receive()).await.map_err(js_error)?;
        if value.is_null() {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        let data: Uint8Array = value.dyn_into().map_err(js_error)?;
        if data.length() as usize > MAX_FRAGMENT {
            return Err(ErrorKind::InvalidData.into());
        }
        Ok(data.to_vec())
    }
}

fn js_error(error: JsValue) -> io::Error {
    io::Error::other(format!("WebRTC: {error:?}"))
}

/// Owns a fresh browser PeerConnection. No renegotiation is exposed.
pub struct BrowserWebRtc {
    channel: Channel,
    offerer: bool,
}

impl Debug for BrowserWebRtc {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrowserWebRtc").finish_non_exhaustive()
    }
}

impl BrowserWebRtc {
    /// Gathers a complete offer, or a complete answer to the supplied offer.
    /// `ice` is a browser RTCConfiguration or `undefined`.
    ///
    /// # Errors
    /// Returns an error on invalid SDP, ICE configuration, or timeout.
    pub async fn gather(ice: &JsValue, offer: Option<String>) -> io::Result<(Self, String)> {
        let offerer = offer.is_none();
        if let Some(offer) = &offer {
            super::binding::validate(offer)?;
        }
        let channel =
            Channel(BrowserChannel::new(ice, MAX_FRAGMENT, queue_messages()).map_err(js_error)?);
        let sdp = platform::timeout(SETUP_TIMEOUT, JsFuture::from(channel.0.gather(offer)))
            .await
            .map_err(|_error| ErrorKind::TimedOut)?
            .map_err(js_error)?
            .as_string()
            .ok_or(ErrorKind::InvalidData)?;
        super::binding::validate(&sdp)?;
        Ok((Self { channel, offerer }, sdp))
    }

    /// Runs mutual Chain admission and SQL on this single-use connection.
    ///
    /// # Errors
    /// Rejects wrong roles, failed connection setup, and failed Chain exchanges.
    pub async fn synchronize(
        self,
        peer: &ChainPeer,
        remote: EndpointPublicKey,
        id: Uuid,
        answer: Option<String>,
    ) -> Result<(), ChainError> {
        let wire = self.connect(peer, remote, answer).await?;
        peer.synchronize(remote, id, wire).await
    }

    /// Runs mutual Chain admission and canonical KV on this single-use connection.
    ///
    /// # Errors
    /// Rejects wrong roles, failed connection setup, and failed Chain exchanges.
    pub async fn synchronize_kv(
        self,
        peer: &ChainPeer,
        remote: EndpointPublicKey,
        id: Uuid,
        answer: Option<String>,
    ) -> Result<(), ChainError> {
        if !peer.is_approved(remote) {
            return Err(ChainError::Denied);
        }
        let wire = self.connect(peer, remote, answer).await?.limit_kv();
        peer.synchronize_kv(remote, id, wire).await
    }

    async fn connect(
        self,
        peer: &ChainPeer,
        remote: EndpointPublicKey,
        answer: Option<String>,
    ) -> Result<WebRtcTransport<Channel>, ChainError> {
        if self.offerer != (peer.public_key() < remote) || self.offerer != answer.is_some() {
            return Err(ChainError::Denied);
        }
        if let Some(answer) = &answer {
            super::binding::validate(answer).map_err(|_error| ChainError::Denied)?;
        }
        platform::timeout(
            SETUP_TIMEOUT,
            JsFuture::from(self.channel.0.connect(answer)),
        )
        .await
        .map_err(|_error| ChainError::Denied)?
        .map_err(|_error| ChainError::Denied)?;
        let local = self
            .channel
            .0
            .local_description()
            .ok_or(ChainError::Denied)?;
        let remote_sdp = self
            .channel
            .0
            .remote_description()
            .ok_or(ChainError::Denied)?;
        let (offer, answer) = if self.offerer {
            (&local, &remote_sdp)
        } else {
            (&remote_sdp, &local)
        };
        WebRtcTransport::new(self.channel, offer, answer).map_err(|_error| ChainError::Denied)
    }
}

#[path = "browser_filesystem.rs"]
mod filesystem;
