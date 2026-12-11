use std::fmt::{self, Debug, Formatter};
use std::io::{self, ErrorKind};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use webrtc_rs::api::{APIBuilder, setting_engine::SettingEngine};
use webrtc_rs::data_channel::RTCDataChannel;
use webrtc_rs::data_channel::data_channel_init::RTCDataChannelInit;
use webrtc_rs::data_channel::data_channel_state::RTCDataChannelState;
use webrtc_rs::ice::mdns::MulticastDnsMode;
use webrtc_rs::ice_transport::ice_server::RTCIceServer;
use webrtc_rs::peer_connection::RTCPeerConnection;
use webrtc_rs::peer_connection::configuration::RTCConfiguration;
use webrtc_rs::peer_connection::policy::ice_transport_policy::RTCIceTransportPolicy;
use webrtc_rs::peer_connection::sdp::session_description::RTCSessionDescription;

use super::{DataChannel, MAX_FRAGMENT, WebRtcTransport, queue_messages};
use crate::{ChainError, ChainPeer, EndpointPublicKey, Uuid};

const SETUP_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_SDP: usize = 16 * 1024;

#[derive(Debug, Default)]
pub struct IceConfig {
    pub servers: Vec<IceServer>,
    pub relay_only: bool,
}

pub struct IceServer {
    pub urls: Vec<String>,
    pub username: String,
    pub credential: String,
}

/// One negotiation. Use a new handle for every exchange or failed attempt.
pub struct NativeWebRtc {
    channel: Channel,
    offerer: bool,
}

impl Debug for IceServer {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("IceServer").finish_non_exhaustive()
    }
}

impl Debug for NativeWebRtc {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeWebRtc").finish_non_exhaustive()
    }
}

struct Channel {
    pc: Arc<RTCPeerConnection>,
    dc: Arc<RTCDataChannel>,
    messages: mpsc::Receiver<Bytes>,
    failed: watch::Receiver<Option<ErrorKind>>,
    runtime: Handle,
}

impl Drop for Channel {
    fn drop(&mut self) {
        let pc = Arc::clone(&self.pc);
        self.runtime.spawn(async move {
            let _result = pc.close().await;
        });
    }
}

impl NativeWebRtc {
    /// Makes a complete offer using the supplied ICE configuration.
    ///
    /// # Errors
    /// Returns an error if the peer cannot gather an offer before the deadline.
    pub async fn offer(ice: IceConfig) -> io::Result<(Self, String)> {
        Self::gather(ice, None).await
    }

    /// Installs the remote offer and makes a complete answer.
    ///
    /// # Errors
    /// Returns an error on invalid SDP or failed gathering.
    pub async fn answer(ice: IceConfig, offer: String) -> io::Result<(Self, String)> {
        Self::gather(ice, Some(offer)).await
    }

    async fn gather(ice: IceConfig, offer: Option<String>) -> io::Result<(Self, String)> {
        platform::timeout(SETUP_TIMEOUT, async move {
            let channel = Channel::open(ice).await?;
            let pc = &channel.pc;
            let offerer = offer.is_none();
            let local = if let Some(offer) = offer {
                super::binding::validate(&offer)?;
                let offer = RTCSessionDescription::offer(offer).map_err(io::Error::other)?;
                pc.set_remote_description(offer)
                    .await
                    .map_err(io::Error::other)?;
                pc.create_answer(None).await
            } else {
                pc.create_offer(None).await
            }
            .map_err(io::Error::other)?;
            let mut gathered = pc.gathering_complete_promise().await;
            pc.set_local_description(local)
                .await
                .map_err(io::Error::other)?;
            let _signal = gathered.recv().await;
            let sdp = pc
                .local_description()
                .await
                .ok_or(ErrorKind::InvalidData)?
                .sdp;
            super::binding::validate(&sdp)?;
            Ok((Self { channel, offerer }, sdp))
        })
        .await
        .map_err(|_error| ErrorKind::TimedOut)?
    }

    /// Runs existing Chain admission and canonical SQL on the negotiated channel.
    /// Supply the answer only on the offerer. No store data is sent before admission.
    ///
    /// # Errors
    /// Rejects the wrong role, setup failure, or a failed Chain exchange.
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
        platform::timeout(SETUP_TIMEOUT, self.into_transport(answer))
            .await
            .map_err(|_error| ChainError::Denied)?
            .map_err(|_error| ChainError::Denied)
    }

    /// Connects a fresh, ordered channel for the native filesystem adapter.
    /// The adapter must authenticate the peers and attach the store before use.
    ///
    /// # Errors
    /// Rejects the wrong negotiation role or a failed connection.
    #[cfg(feature = "native")]
    pub async fn filesystem_wire(
        self,
        peer: &ChainPeer,
        remote: EndpointPublicKey,
        answer: Option<String>,
    ) -> Result<impl crate::ChainTransport<Error = io::Error>, ChainError> {
        if self.offerer != (peer.public_key() < remote) || self.offerer != answer.is_some() {
            return Err(ChainError::Denied);
        }
        platform::timeout(SETUP_TIMEOUT, self.into_transport(answer))
            .await
            .map_err(|_| ChainError::Denied)?
            .map_err(|_| ChainError::Denied)
    }

    async fn into_transport(
        mut self,
        answer: Option<String>,
    ) -> io::Result<WebRtcTransport<Channel>> {
        let pc = &self.channel.pc;
        if let Some(answer) = answer {
            if answer.len() > MAX_SDP {
                return Err(ErrorKind::InvalidData.into());
            }
            super::binding::validate(&answer)?;
            let answer = RTCSessionDescription::answer(answer).map_err(io::Error::other)?;
            pc.set_remote_description(answer)
                .await
                .map_err(io::Error::other)?;
        }
        let local = pc
            .local_description()
            .await
            .ok_or(ErrorKind::InvalidData)?
            .sdp;
        let remote = pc
            .remote_description()
            .await
            .ok_or(ErrorKind::InvalidData)?
            .sdp;
        self.channel.wait_writable().await?;
        let (offer, answer) = if self.offerer {
            (&local, &remote)
        } else {
            (&remote, &local)
        };
        WebRtcTransport::new(self.channel, offer, answer)
    }
}

impl Channel {
    async fn open(ice: IceConfig) -> io::Result<Self> {
        let runtime = Handle::try_current().map_err(io::Error::other)?;
        let mut settings = SettingEngine::default();
        settings.set_ice_multicast_dns_mode(MulticastDnsMode::QueryOnly);
        let api = APIBuilder::new().with_setting_engine(settings).build();
        let pc = Arc::new(
            api.new_peer_connection(RTCConfiguration {
                ice_servers: ice
                    .servers
                    .into_iter()
                    .map(|server| RTCIceServer {
                        urls: server.urls,
                        username: server.username,
                        credential: server.credential,
                    })
                    .collect(),
                ice_transport_policy: if ice.relay_only {
                    RTCIceTransportPolicy::Relay
                } else {
                    RTCIceTransportPolicy::All
                },
                ..Default::default()
            })
            .await
            .map_err(io::Error::other)?,
        );
        let dc = match pc
            .create_data_channel(
                "of-chain",
                Some(RTCDataChannelInit {
                    ordered: Some(true),
                    negotiated: Some(0),
                    ..Default::default()
                }),
            )
            .await
        {
            Ok(dc) => dc,
            Err(error) => {
                let _result = pc.close().await;
                return Err(io::Error::other(error));
            }
        };
        let (send, messages) = mpsc::channel(queue_messages());
        let (fail, failed) = watch::channel(None);
        let close = fail.clone();
        dc.on_close(Box::new(move || {
            close.send_if_modified(|status| {
                if status.is_some() {
                    return false;
                }
                *status = Some(ErrorKind::UnexpectedEof);
                true
            });
            Box::pin(async {})
        }));
        let error = fail.clone();
        dc.on_error(Box::new(move |_error| {
            error.send_if_modified(|status| {
                if status.is_some() {
                    return false;
                }
                *status = Some(ErrorKind::BrokenPipe);
                true
            });
            Box::pin(async {})
        }));
        dc.on_message(Box::new(move |message| {
            if fail.borrow().is_none()
                && (message.is_string
                    || message.data.len() > MAX_FRAGMENT
                    || send.try_send(message.data).is_err())
            {
                fail.send_replace(Some(ErrorKind::InvalidData));
            }
            Box::pin(async {})
        }));
        Ok(Self {
            pc,
            dc,
            messages,
            failed,
            runtime,
        })
    }

    async fn wait_writable(&mut self) -> io::Result<()> {
        loop {
            if self.failed.borrow().is_some() {
                return Err(ErrorKind::BrokenPipe.into());
            }
            match self.dc.ready_state() {
                RTCDataChannelState::Open
                    if self.dc.buffered_amount().await <= MAX_FRAGMENT * 4 =>
                {
                    return Ok(());
                }
                RTCDataChannelState::Connecting | RTCDataChannelState::Open => (),
                _ => return Err(ErrorKind::BrokenPipe.into()),
            }
            tokio::select! {
                _ = self.failed.changed() => return Err(ErrorKind::BrokenPipe.into()),
                () = platform::sleep(Duration::from_millis(4)) => (),
            }
        }
    }
}

impl DataChannel for Channel {
    async fn send_message(&mut self, message: &[u8]) -> io::Result<()> {
        self.wait_writable().await?;
        let count = self
            .dc
            .send(&Bytes::copy_from_slice(message))
            .await
            .map_err(io::Error::other)?;
        if count != message.len() {
            return Err(ErrorKind::WriteZero.into());
        }
        Ok(())
    }

    async fn receive_message(&mut self) -> io::Result<Vec<u8>> {
        loop {
            let status = *self.failed.borrow_and_update();
            if let Some(status) = status {
                if status == ErrorKind::UnexpectedEof
                    && let Ok(bytes) = self.messages.try_recv()
                {
                    return Ok(bytes.to_vec());
                }
                return Err(status.into());
            }
            tokio::select! {
                biased;
                _ = self.failed.changed() => (),
                message = self.messages.recv() => return message.map(|bytes| bytes.to_vec()).ok_or_else(|| ErrorKind::BrokenPipe.into()),
            }
        }
    }
}
