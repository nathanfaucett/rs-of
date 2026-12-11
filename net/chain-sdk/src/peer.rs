use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::{self, Debug, Display, Formatter};
#[cfg(not(target_arch = "wasm32"))]
use std::future::ready;
use std::sync::Mutex;
use std::time::Duration;

use ofdb_sql::{Database, SessionConfig, SyncRole};
use platform::timeout;
use tokio::sync::watch;
use uuid::{Uuid, Version};

use crate::admission::{
    ChainTransport, EndpointKey, EndpointPublicKey, MAX_PROTOCOL_BYTES, accept_sql, attach_sql,
    authenticate, receive_sql, verifying_key,
};

#[cfg(all(
    feature = "native",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
pub mod native;

#[cfg(any(
    all(feature = "native-replica", not(target_arch = "wasm32")),
    all(feature = "webrtc-browser", target_arch = "wasm32")
))]
#[path = "replica.rs"]
mod replica;

#[cfg(all(feature = "webrtc-browser", target_arch = "wasm32"))]
#[path = "webrtc/filesystem_admission.rs"]
mod filesystem_admission;
#[cfg(feature = "kv")]
mod kv;

#[cfg(all(
    feature = "native",
    feature = "webrtc-native",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
mod webrtc_rendezvous;

mod pairing;
pub use pairing::PairingInvitation;

#[cfg(feature = "webrtc")]
use crate::admission::sign;
#[cfg(feature = "webrtc")]
use crate::webrtc_signal::{SignalKind, transcript};

const SESSION_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChainError {
    InvalidRegistration,
    Randomness,
    Denied,
    Busy,
    ExchangeFailed,
}

impl Display for ChainError {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidRegistration => "invalid Chain or store registration",
            Self::Randomness => "system randomness unavailable",
            Self::Denied => "Chain admission denied",
            Self::Busy => "Chain exchange already active",
            Self::ExchangeFailed => "Chain exchange failed",
        })
    }
}

impl Error for ChainError {}

/// One Endpoint and its independent in-memory ACL for a Chain.
pub struct ChainPeer {
    chain: Uuid,
    protocol: String,
    key: EndpointKey,
    acl: Mutex<BTreeMap<EndpointPublicKey, watch::Sender<()>>>,
    stores: BTreeMap<Uuid, Database>,
    #[cfg(feature = "kv")]
    kv_stores: BTreeMap<Uuid, kv::Store>,
    #[cfg(any(
        all(feature = "native-replica", not(target_arch = "wasm32")),
        all(feature = "webrtc-browser", target_arch = "wasm32")
    ))]
    replicas: BTreeMap<Uuid, replica::ValidatedSql>,
    sessions: Mutex<BTreeSet<Uuid>>,
    #[cfg(all(
        feature = "native",
        feature = "webrtc-native",
        any(target_os = "linux", target_os = "macos", target_os = "windows")
    ))]
    webrtc_attempts: Mutex<BTreeSet<EndpointPublicKey>>,
}

impl Debug for ChainPeer {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChainPeer").finish_non_exhaustive()
    }
}

impl ChainPeer {
    /// Creates a Peer with an empty ACL. The caller generates and shares a random
    /// UUID out of band and uses the same application protocol on both ends.
    ///
    /// # Errors
    /// Rejects a non-v4 UUID or a protocol outside 1–128 bytes.
    pub fn new(chain: Uuid, protocol: &str, key: EndpointKey) -> Result<Self, ChainError> {
        if chain.get_version() != Some(Version::Random)
            || protocol.is_empty()
            || protocol.len() > MAX_PROTOCOL_BYTES
        {
            return Err(ChainError::InvalidRegistration);
        }
        Ok(Self {
            chain,
            protocol: protocol.into(),
            key,
            acl: Mutex::default(),
            stores: BTreeMap::new(),
            #[cfg(feature = "kv")]
            kv_stores: BTreeMap::new(),
            #[cfg(any(
                all(feature = "native-replica", not(target_arch = "wasm32")),
                all(feature = "webrtc-browser", target_arch = "wasm32")
            ))]
            replicas: BTreeMap::new(),
            sessions: Mutex::default(),
            #[cfg(all(
                feature = "native",
                feature = "webrtc-native",
                any(target_os = "linux", target_os = "macos", target_os = "windows")
            ))]
            webrtc_attempts: Mutex::default(),
        })
    }

    #[must_use]
    pub fn public_key(&self) -> EndpointPublicKey {
        self.key.public_key()
    }

    /// Identifies the Chain without disclosing local identity material.
    #[must_use]
    pub const fn chain(&self) -> Uuid {
        self.chain
    }

    /// Signs one bounded rendezvous description for an approved Endpoint.
    ///
    /// # Errors
    /// Rejects malformed signaling metadata or a key without local approval.
    #[cfg(feature = "webrtc")]
    pub fn sign_webrtc_signal(
        &self,
        remote: EndpointPublicKey,
        nonce: [u8; 32],
        attempt: Uuid,
        kind: SignalKind,
        sdp: &str,
    ) -> Result<[u8; 64], ChainError> {
        let _approval = self.approval(remote)?;
        let local = self.public_key();
        if (local < remote) != (kind == SignalKind::Offer)
            || attempt.get_version() != Some(Version::Random)
            || sdp.len() > 16 * 1024
            || !sdp.starts_with("v=0\r\n")
        {
            return Err(ChainError::Denied);
        }
        let message = transcript(self.chain, local, remote, nonce, attempt, kind, sdp);
        Ok(sign(&self.key, &message))
    }

    /// Approves a key learned from an independently trusted source.
    ///
    /// # Errors
    /// Rejects an invalid, weak, or local key.
    ///
    /// # Panics
    /// Panics if the ACL lock is poisoned.
    pub fn approve(&self, peer: EndpointPublicKey) -> Result<(), ChainError> {
        self.validate_peer_key(peer)?;
        self.acl
            .lock()
            .expect("ACL lock")
            .entry(peer)
            .or_insert_with(|| watch::channel(()).0);
        Ok(())
    }

    /// Checks a prospective approval without changing the ACL.
    ///
    /// # Errors
    /// Rejects an invalid, weak, or local key.
    pub fn validate_peer_key(&self, peer: EndpointPublicKey) -> Result<(), ChainError> {
        verifying_key(peer)?;
        if peer == self.public_key() {
            return Err(ChainError::Denied);
        }
        Ok(())
    }

    /// Reports whether this Endpoint has an active local approval.
    ///
    /// # Panics
    /// Panics if the ACL lock is poisoned.
    #[must_use]
    pub fn is_approved(&self, peer: EndpointPublicKey) -> bool {
        self.approval(peer).is_ok()
    }

    /// Cancels work under this approval. Reapproval does not revive older work.
    ///
    /// # Panics
    /// Panics if the ACL lock is poisoned.
    pub fn revoke(&self, peer: EndpointPublicKey) {
        self.acl.lock().expect("ACL lock").remove(&peer);
    }

    /// Registers a trusted local database.
    ///
    /// This does not validate vault schema, introduce a new Replica, or
    /// implement guarded publication.
    ///
    /// # Errors
    /// Rejects an already registered store ID.
    pub fn register_sql(&mut self, id: Uuid, database: Database) -> Result<(), ChainError> {
        #[cfg(any(
            all(feature = "native-replica", not(target_arch = "wasm32")),
            all(feature = "webrtc-browser", target_arch = "wasm32")
        ))]
        if self.replicas.contains_key(&id) {
            return Err(ChainError::InvalidRegistration);
        }
        let Entry::Vacant(slot) = self.stores.entry(id) else {
            return Err(ChainError::InvalidRegistration);
        };
        slot.insert(database);
        Ok(())
    }

    /// Runs one exchange on an owned, fresh channel.
    ///
    /// The lower public key initiates. Supply a new channel after any result.
    /// On native platforms, call from a Tokio runtime with time enabled.
    ///
    /// # Errors
    /// Fails on a concurrent attempt for this store, failed mutual
    /// admission, a 30-second deadline, or a history exchange error.
    ///
    /// # Panics
    /// Panics without a Tokio timer or if an internal lock is poisoned.
    pub async fn synchronize<T: ChainTransport>(
        &self,
        peer: EndpointPublicKey,
        id: Uuid,
        wire: T,
    ) -> Result<(), ChainError>
    where
        T::Error: Display + platform::MaybeSend,
    {
        let mut approval = self.approval(peer)?;
        self.require_sql(id)?;
        let check = approval.clone();
        let mut wire = wire;
        let exchange = self.exchange_sql(peer, Some(id), &mut wire, check);
        tokio::select! {
            biased;
            _ = approval.changed() => Err(ChainError::Denied),
            result = timeout(SESSION_TIMEOUT, exchange) => result.unwrap_or(Err(ChainError::Denied)),
        }
    }

    fn require_sql(&self, id: Uuid) -> Result<(), ChainError> {
        let registered = self.stores.contains_key(&id);
        #[cfg(any(
            all(feature = "native-replica", not(target_arch = "wasm32")),
            all(feature = "webrtc-browser", target_arch = "wasm32")
        ))]
        let registered = registered || self.replicas.contains_key(&id);
        registered.then_some(()).ok_or(ChainError::Denied)
    }

    fn role(&self, peer: EndpointPublicKey) -> SyncRole {
        if self.public_key() < peer {
            SyncRole::Initiator
        } else {
            SyncRole::Responder
        }
    }

    fn approval(&self, peer: EndpointPublicKey) -> Result<watch::Receiver<()>, ChainError> {
        self.acl
            .lock()
            .expect("ACL lock")
            .get(&peer)
            .map(watch::Sender::subscribe)
            .ok_or(ChainError::Denied)
    }

    async fn exchange_sql<T: ChainTransport>(
        &self,
        peer: EndpointPublicKey,
        requested: Option<Uuid>,
        wire: &mut T,
        approval: watch::Receiver<()>,
    ) -> Result<(), ChainError>
    where
        T::Error: Display + platform::MaybeSend,
    {
        let remote = verifying_key(peer)?;
        let role = self.role(peer);
        let _known_session = requested
            .map(|id| Session::acquire(&self.sessions, id))
            .transpose()?;
        authenticate(wire, role, self.chain, &self.protocol, &self.key, &remote).await?;
        #[cfg(any(
            all(feature = "native-replica", not(target_arch = "wasm32")),
            all(feature = "webrtc-browser", target_arch = "wasm32")
        ))]
        if let Some((id, replica)) =
            requested.and_then(|id| self.replicas.get(&id).map(|replica| (id, replica)))
        {
            let scope =
                replica::ReplicaScope::new(self.chain, &self.protocol, id, self.public_key(), peer);
            replica.exchange(wire, &approval, role, scope).await?;
            return wire
                .finish(role)
                .await
                .map_err(|_error| ChainError::ExchangeFailed);
        }
        let id = match requested {
            Some(id) => id,
            None if role == SyncRole::Responder => receive_sql(wire).await?,
            None => return Err(ChainError::Denied),
        };
        let database = self.stores.get(&id).ok_or(ChainError::Denied)?;
        let _incoming_session = if requested.is_some() {
            attach_sql(wire, role, id).await?;
            None
        } else {
            let session = Session::acquire(&self.sessions, id)?;
            accept_sql(wire, id).await?;
            Some(session)
        };
        let check = || {
            approval
                .has_changed()
                .is_ok()
                .then_some(())
                .ok_or_else(|| "Chain admission denied".into())
        };
        let config = SessionConfig::default();
        #[cfg(not(target_arch = "wasm32"))]
        let exchange = database.exchange_resource_history(wire, &config, role, || ready(check()));
        #[cfg(target_arch = "wasm32")]
        let exchange =
            database.exchange_resource_history_memory_checked(wire, &config, role, check);
        exchange
            .await
            .map_err(|_error| ChainError::ExchangeFailed)?;
        wire.finish(role)
            .await
            .map_err(|_error| ChainError::ExchangeFailed)
    }
}

struct Session<'a, T: Copy + Ord> {
    sessions: &'a Mutex<BTreeSet<T>>,
    scope: T,
}

impl<'a, T: Copy + Ord> Session<'a, T> {
    fn acquire(sessions: &'a Mutex<BTreeSet<T>>, scope: T) -> Result<Self, ChainError> {
        if !sessions.lock().expect("session lock").insert(scope) {
            return Err(ChainError::Busy);
        }
        Ok(Self { sessions, scope })
    }
}

impl<T: Copy + Ord> Drop for Session<'_, T> {
    fn drop(&mut self) {
        self.sessions
            .lock()
            .expect("session lock")
            .remove(&self.scope);
    }
}
