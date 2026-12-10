use std::sync::Arc;

use iroh::EndpointAddr;
use iroh::endpoint::{Builder, Connection, QuicTransportConfig, VarInt, presets::Preset};
use iroh::protocol::{AcceptError, ProtocolHandler, Router};
use iroh_chain::Server;
use tokio::sync::{Semaphore, watch};
use tokio::time::timeout;
use uuid::Uuid;

use super::{NativeChainError, NativeChainTrust};
use crate::ChainError;
use crate::peer::SESSION_TIMEOUT;

#[path = "wire.rs"]
mod wire;
use wire::{SessionConnection, Wire};

#[path = "rendezvous.rs"]
mod rendezvous;

#[path = "filesystem.rs"]
mod filesystem;
pub use filesystem::{FilesystemRegistration, RegisteredFilesystem};

#[path = "kv.rs"]
mod kv;
pub use kv::KvStores;

#[derive(Clone, Copy, Debug)]
pub enum Protocol {
    Sql,
    Kv,
}

impl Protocol {
    const fn alpn(self) -> &'static [u8] {
        match self {
            Self::Sql => b"of-chain/direct-sql/1",
            Self::Kv => kv::ALPN,
        }
    }

    async fn exchange(
        self,
        trust: &NativeChainTrust,
        key: [u8; 32],
        store: Option<Uuid>,
        wire: &mut Wire,
        approval: watch::Receiver<()>,
    ) -> Result<(), ChainError> {
        match self {
            Self::Sql => Box::pin(trust.peer.exchange_sql(key, store, wire, approval)).await,
            Self::Kv => Box::pin(trust.exchange_kv(key, store, wire, approval)).await,
        }
    }
}
const MAX_PENDING: usize = 32;

/// A Chain Peer listening for authenticated, explicitly approved exchanges.
#[derive(Debug)]
pub struct NativeChainPeer {
    router: Router,
    outbound: Semaphore,
    trust: Arc<NativeChainTrust>,
}

impl NativeChainTrust {
    /// Starts Iroh with the caller's explicit discovery and relay configuration.
    /// Register local stores before starting the listener.
    ///
    /// # Errors
    /// Returns an error if Iroh cannot bind.
    ///
    /// # Panics
    /// Panics if called outside an Iroh-compatible Tokio runtime.
    pub async fn bind(mut self, preset: impl Preset) -> Result<NativeChainPeer, NativeChainError> {
        let secret = self.secret.take().expect("offline trust owns its identity");
        let server = Server::bind_with_secret_key(Bounded(preset), secret, self.allowed.clone())
            .await
            .map_err(transport)?;
        let trust = Arc::new(self);
        let router = Router::builder(server.endpoint().clone())
            .accept(
                Protocol::Sql.alpn(),
                Incoming(
                    Arc::clone(&trust),
                    Semaphore::new(MAX_PENDING),
                    Protocol::Sql,
                ),
            )
            .accept(
                Protocol::Kv.alpn(),
                Incoming(
                    Arc::clone(&trust),
                    Semaphore::new(MAX_PENDING),
                    Protocol::Kv,
                ),
            )
            .accept(
                filesystem::METADATA,
                filesystem::Incoming::new(&trust, filesystem::METADATA),
            )
            .accept(
                filesystem::CONTENT,
                filesystem::Incoming::new(&trust, filesystem::CONTENT),
            )
            .spawn();
        Ok(NativeChainPeer {
            router,
            outbound: Semaphore::new(MAX_PENDING),
            trust,
        })
    }
}

impl NativeChainPeer {
    #[must_use]
    pub fn addr(&self) -> EndpointAddr {
        self.router.endpoint().addr()
    }

    #[must_use]
    pub fn trust(&self) -> &NativeChainTrust {
        &self.trust
    }

    /// Starts a fresh bidirectional exchange with a known Endpoint address.
    /// Only the lower public key initiates; the other Peer serves automatically.
    ///
    /// # Errors
    /// Fails if the local Endpoint is not the initiator, admission is denied,
    /// another exchange holds the store gate, or transport or history fails.
    pub async fn synchronize(
        &self,
        remote: EndpointAddr,
        store: Uuid,
    ) -> Result<(), NativeChainError> {
        self.synchronize_protocol(remote, store, Protocol::Sql)
            .await
    }

    async fn synchronize_protocol(
        &self,
        remote: EndpointAddr,
        store: Uuid,
        protocol: Protocol,
    ) -> Result<(), NativeChainError> {
        let key = *remote.id.as_bytes();
        if self.trust.public_key() >= key {
            return Err(ChainError::Denied.into());
        }
        let approval = self.trust.peer.approval(key)?;
        let _permit = self
            .outbound
            .try_acquire()
            .map_err(|_error| ChainError::Busy)?;
        let check = approval.clone();
        run_approved(approval, async {
            let connection = self
                .router
                .endpoint()
                .connect(remote, protocol.alpn())
                .await
                .map_err(transport)?;
            let connection = SessionConnection(connection);
            let (send, recv) = connection.0.open_bi().await.map_err(transport)?;
            let mut wire = Wire::new(&connection.0, send, recv, check.clone(), protocol)?;
            protocol
                .exchange(&self.trust, key, Some(store), &mut wire, check)
                .await?;
            wire.finish().await
        })
        .await
    }

    /// Closes the Endpoint and stops inbound sessions.
    ///
    /// # Errors
    /// Fails if the Iroh router cannot shut down.
    pub async fn close(self) -> Result<(), NativeChainError> {
        self.router.shutdown().await.map_err(transport)
    }
}

#[derive(Debug)]
struct Incoming(Arc<NativeChainTrust>, Semaphore, Protocol);

impl ProtocolHandler for Incoming {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let connection = SessionConnection(connection);
        let key = *connection.0.remote_id().as_bytes();
        if key >= self.0.public_key() {
            return Ok(());
        }
        let Ok(_permit) = self.1.try_acquire() else {
            return Ok(());
        };
        let Ok(approval) = self.0.peer.approval(key) else {
            return Ok(());
        };
        let check = approval.clone();
        let _ = run_approved(approval, async {
            let (send, recv) = connection.0.accept_bi().await.map_err(transport)?;
            let mut wire = Wire::new(&connection.0, send, recv, check.clone(), self.2)?;
            self.2
                .exchange(&self.0, key, None, &mut wire, check)
                .await?;
            wire.finish().await?;
            connection.0.closed().await;
            Ok(())
        })
        .await;
        Ok(())
    }
}

struct Bounded<P>(P);

impl<P: Preset> Preset for Bounded<P> {
    fn apply(self, builder: Builder) -> Builder {
        self.0.apply(builder).transport_config(
            QuicTransportConfig::builder()
                .max_concurrent_bidi_streams(VarInt::from_u32(1))
                .max_concurrent_uni_streams(VarInt::from_u32(0))
                .build(),
        )
    }
}

async fn run_approved(
    mut approval: watch::Receiver<()>,
    work: impl Future<Output = Result<(), NativeChainError>>,
) -> Result<(), NativeChainError> {
    tokio::select! {
        biased;
        _ = approval.changed() => Err(ChainError::Denied.into()),
        result = timeout(SESSION_TIMEOUT, work) => result.unwrap_or(Err(NativeChainError::Transport)),
    }
}

fn transport<E>(_error: E) -> NativeChainError {
    NativeChainError::Transport
}
