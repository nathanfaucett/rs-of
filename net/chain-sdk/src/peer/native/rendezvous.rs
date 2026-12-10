use iroh::EndpointAddr;
use uuid::Uuid;

use super::{NativeChainError, NativeChainPeer};
use crate::ChainError;
use crate::rendezvous::{RendezvousClient, RendezvousError};

impl NativeChainPeer {
    /// Advertises the supplied local Iroh addresses with a fresh signed challenge.
    /// Schedule heartbeats separately from synchronization. Only advertise addresses
    /// that the caller wants to disclose to rendezvous and other Chain Peers.
    ///
    /// # Errors
    /// Fails if the address has a different Endpoint ID or registration fails.
    pub async fn heartbeat(
        &self,
        client: &RendezvousClient,
        local: EndpointAddr,
    ) -> Result<(), RendezvousError> {
        let trust = self.trust();
        client.register(trust.chain(), &trust.peer.key, local).await
    }

    /// Attempts a fresh exchange regardless of presence. Pass an ID-only address
    /// to use configured Iroh discovery, or include already known dial addresses.
    /// Run this for commit, wake, focus, or explicit attempts without a presence gate.
    ///
    /// # Errors
    /// Returns the same admission, transport and history errors as `synchronize`.
    pub async fn synchronize_with_rendezvous(
        &self,
        client: &RendezvousClient,
        remote: EndpointAddr,
        store: Uuid,
    ) -> Result<(), NativeChainError> {
        let key = *remote.id.as_bytes();
        if self.trust().public_key() >= key {
            return Err(ChainError::Denied.into());
        }
        let remote = self.resolve_rendezvous(client, remote).await?;
        self.synchronize(remote, store).await
    }

    /// Adds a rendezvous hint to a caller-supplied address for an approved Peer.
    /// On an absent hint or service failure, returns the original address.
    ///
    /// # Errors
    /// Rejects an Endpoint that is not locally approved.
    pub async fn resolve_rendezvous(
        &self,
        client: &RendezvousClient,
        mut remote: EndpointAddr,
    ) -> Result<EndpointAddr, NativeChainError> {
        self.trust().peer.approval(*remote.id.as_bytes())?;
        if let Ok(Some(hint)) = client.lookup(self.trust().chain(), remote.id).await {
            remote = remote.with_addrs(hint.addrs);
        }
        Ok(remote)
    }
}
