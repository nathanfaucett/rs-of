use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::{self, Debug, Display, Formatter};
use std::future::ready;
use std::sync::Mutex;
use std::time::Duration;

use ofdb_sql::{Database, SessionConfig, SyncRole};
use tokio::sync::watch;
use tokio::time::timeout;
use uuid::{Uuid, Version};

use crate::admission::{
    ChainTransport, EndpointKey, EndpointPublicKey, MAX_PROTOCOL_BYTES, attach_sql, authenticate,
    verifying_key,
};

#[cfg(all(feature = "native-replica", not(target_arch = "wasm32")))]
#[path = "replica.rs"]
mod replica;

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
            Self::InvalidRegistration => "invalid Chain or SQL registration",
            Self::Randomness => "system randomness unavailable",
            Self::Denied => "Chain admission denied",
            Self::Busy => "Chain SQL exchange already active",
            Self::ExchangeFailed => "Chain SQL exchange failed",
        })
    }
}

impl Error for ChainError {}

/// One ephemeral Endpoint and its independent local ACL for a Chain.
pub struct ChainPeer {
    chain: Uuid,
    protocol: String,
    key: EndpointKey,
    acl: Mutex<BTreeMap<EndpointPublicKey, watch::Sender<()>>>,
    stores: BTreeMap<Uuid, Database>,
    #[cfg(all(feature = "native-replica", not(target_arch = "wasm32")))]
    replicas: BTreeMap<Uuid, replica::ValidatedSql>,
    sessions: Sessions,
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
            #[cfg(all(feature = "native-replica", not(target_arch = "wasm32")))]
            replicas: BTreeMap::new(),
            sessions: Mutex::default(),
        })
    }

    #[must_use]
    pub fn public_key(&self) -> EndpointPublicKey {
        self.key.public_key()
    }

    /// Approves a key learned from an independently trusted source.
    ///
    /// # Errors
    /// Rejects an invalid, weak, or local key.
    ///
    /// # Panics
    /// Panics if the ACL lock is poisoned.
    pub fn approve(&self, peer: EndpointPublicKey) -> Result<(), ChainError> {
        verifying_key(peer)?;
        if peer == self.public_key() {
            return Err(ChainError::Denied);
        }
        self.acl
            .lock()
            .expect("ACL lock")
            .entry(peer)
            .or_insert_with(|| watch::channel(()).0);
        Ok(())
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
        #[cfg(all(feature = "native-replica", not(target_arch = "wasm32")))]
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
    /// Call from a Tokio runtime with time enabled.
    ///
    /// # Errors
    /// Fails on a concurrent attempt for this peer and store, failed mutual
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
        T::Error: Display + Send,
    {
        let mut approval = self
            .acl
            .lock()
            .expect("ACL lock")
            .get(&peer)
            .ok_or(ChainError::Denied)?
            .subscribe();
        let check = approval.clone();
        let database = self.stores.get(&id);
        #[cfg(all(feature = "native-replica", not(target_arch = "wasm32")))]
        let replica = self.replicas.get(&id);
        let registered = database.is_some();
        #[cfg(all(feature = "native-replica", not(target_arch = "wasm32")))]
        let registered = registered || replica.is_some();
        if !registered {
            return Err(ChainError::Denied);
        }
        let remote = verifying_key(peer)?;
        let role = if self.public_key() < peer {
            SyncRole::Initiator
        } else {
            SyncRole::Responder
        };
        let _session = Session::acquire(&self.sessions, (peer, id))?;

        let mut wire = wire;
        let exchange = async {
            authenticate(
                &mut wire,
                role,
                self.chain,
                &self.protocol,
                &self.key,
                &remote,
            )
            .await?;
            #[cfg(all(feature = "native-replica", not(target_arch = "wasm32")))]
            if let Some(replica) = replica {
                let scope = replica::ReplicaScope::new(
                    self.chain,
                    &self.protocol,
                    id,
                    self.public_key(),
                    peer,
                );
                return replica.exchange(&mut wire, &check, role, scope).await;
            }
            attach_sql(&mut wire, role, id).await?;
            database
                .ok_or(ChainError::Denied)?
                .exchange_resource_history(&mut wire, &SessionConfig::default(), role, || {
                    let active = check.has_changed().is_ok();
                    ready(
                        active
                            .then_some(())
                            .ok_or_else(|| "Chain admission denied".into()),
                    )
                })
                .await
                .map_err(|_error| ChainError::ExchangeFailed)?;
            Ok(())
        };
        tokio::select! {
            biased;
            _ = approval.changed() => Err(ChainError::Denied),
            result = timeout(SESSION_TIMEOUT, exchange) => result.unwrap_or(Err(ChainError::Denied)),
        }
    }
}

type Sessions = Mutex<BTreeSet<(EndpointPublicKey, Uuid)>>;

struct Session<'a> {
    sessions: &'a Sessions,
    scope: (EndpointPublicKey, Uuid),
}

impl<'a> Session<'a> {
    fn acquire(
        sessions: &'a Sessions,
        scope: (EndpointPublicKey, Uuid),
    ) -> Result<Self, ChainError> {
        if !sessions.lock().expect("session lock").insert(scope) {
            return Err(ChainError::Busy);
        }
        Ok(Self { sessions, scope })
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        self.sessions
            .lock()
            .expect("session lock")
            .remove(&self.scope);
    }
}
