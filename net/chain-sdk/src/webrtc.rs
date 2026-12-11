//! Framing and transcript binding for one fresh reliable, ordered `DataChannel`.
use std::fmt::{self, Debug, Formatter};
use std::io::{self, ErrorKind};

use ofdb_sql::SyncRole;
use ofdb_sql::history::MAX_MESSAGE_BYTES;

pub use crate::webrtc_signal::SignalKind;

use crate::{ChainTransport, SyncTransport};

mod binding;
mod filesystem;
pub use filesystem::FilesystemExchange;
#[cfg(all(
    feature = "webrtc-native",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
mod native;
#[cfg(all(
    feature = "webrtc-native",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
pub use native::{IceConfig, IceServer, NativeWebRtc};
#[cfg(all(feature = "webrtc-browser", target_arch = "wasm32"))]
mod browser;
#[cfg(all(feature = "webrtc-browser", target_arch = "wasm32"))]
pub use browser::BrowserWebRtc;

pub const MAX_FRAGMENT: usize = 16 * 1024;
#[cfg(any(
    all(
        feature = "webrtc-native",
        any(target_os = "linux", target_os = "macos", target_os = "windows")
    ),
    all(feature = "webrtc-browser", target_arch = "wasm32")
))]
fn queue_messages() -> usize {
    MAX_MESSAGE_BYTES
        .max(ofdb_kv::SyncConfig::default().max_frame_bytes)
        .div_ceil(MAX_FRAGMENT)
        + 1
}

/// One single-use message channel. Implementations must bound the incoming
/// message and queue before copying, apply backpressure, and close on drop.
pub trait DataChannel: platform::MaybeSend {
    fn send_message(
        &mut self,
        message: &[u8],
    ) -> impl Future<Output = io::Result<()>> + platform::MaybeSend;
    fn receive_message(
        &mut self,
    ) -> impl Future<Output = io::Result<Vec<u8>>> + platform::MaybeSend;
}

pub struct WebRtcTransport<C> {
    channel: C,
    binding: [u8; 32],
    frame_limit: usize,
}

impl<C> Debug for WebRtcTransport<C> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebRtcTransport").finish_non_exhaustive()
    }
}

impl<C: DataChannel> WebRtcTransport<C> {
    /// Takes ownership of one fresh channel. The descriptions must come from
    /// the connection itself, never directly from a rendezvous response.
    ///
    /// # Errors
    /// Rejects descriptions outside the single-data-media profile.
    pub fn new(channel: C, offer: &str, answer: &str) -> io::Result<Self> {
        Ok(Self {
            channel,
            binding: binding::derive(offer, answer)?,
            frame_limit: MAX_MESSAGE_BYTES,
        })
    }

    #[cfg(any(
        all(
            feature = "webrtc-native",
            any(target_os = "linux", target_os = "macos", target_os = "windows")
        ),
        all(feature = "webrtc-browser", target_arch = "wasm32")
    ))]
    fn limit_kv(mut self) -> Self {
        self.frame_limit = ofdb_kv::SyncConfig::default().max_frame_bytes;
        self
    }
}

impl<C: DataChannel> SyncTransport for WebRtcTransport<C> {
    type Error = io::Error;

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        if frame.is_empty() || frame.len() > self.frame_limit {
            return Err(ErrorKind::InvalidData.into());
        }
        let size = u32::try_from(frame.len()).map_err(io::Error::other)?;
        self.channel.send_message(&size.to_be_bytes()).await?;
        for fragment in frame.chunks(MAX_FRAGMENT) {
            self.channel.send_message(fragment).await?;
        }
        Ok(())
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        let header = self.channel.receive_message().await?;
        let size = u32::from_be_bytes(header.try_into().map_err(|_error| ErrorKind::InvalidData)?)
            as usize;
        if size == 0 || size > self.frame_limit {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut frame = Vec::with_capacity(size);
        while frame.len() < size {
            let fragment = self.channel.receive_message().await?;
            if fragment.len() != MAX_FRAGMENT.min(size - frame.len()) {
                return Err(ErrorKind::InvalidData.into());
            }
            frame.extend(fragment);
        }
        Ok(frame)
    }
}

impl<C: DataChannel> ChainTransport for WebRtcTransport<C> {
    fn channel_binding(&self) -> [u8; 32] {
        self.binding
    }

    async fn finish(&mut self, role: SyncRole) -> io::Result<()> {
        // Without this exchange, closing a PeerConnection can discard the last
        // history frame even though its send was accepted into the SCTP queue.
        const FIN: &[u8] = b"of-chain/webrtc-finish\x01";
        const ACK: &[u8] = b"of-chain/webrtc-finish-ack\x01";
        match role {
            SyncRole::Responder => {
                self.channel.send_message(FIN).await?;
                if self.channel.receive_message().await? != ACK {
                    return Err(ErrorKind::InvalidData.into());
                }
            }
            SyncRole::Initiator => {
                if self.channel.receive_message().await? != FIN {
                    return Err(ErrorKind::InvalidData.into());
                }
                self.channel.send_message(ACK).await?;
                match self.channel.receive_message().await {
                    Err(error) if error.kind() == ErrorKind::UnexpectedEof => (),
                    Err(error) => return Err(error),
                    Ok(_) => return Err(ErrorKind::InvalidData.into()),
                }
            }
        }
        Ok(())
    }
}
