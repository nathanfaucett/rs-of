use std::collections::BTreeMap;
use std::fmt::{self, Debug, Formatter};
use std::fs::{File, OpenOptions};
use std::io::{BufReader, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use iroh::{EndpointId, SecretKey};
use iroh_chain::EndpointIdStore;
use key::SecretStore;
use ofdb_sql::Database;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use uuid::Uuid;
use zeroize::Zeroizing;

#[cfg(feature = "webrtc-native")]
use crate::{rendezvous::RendezvousClient, webrtc::IceConfig};

use super::NativeChainError;
use crate::admission::verifying_key;
use crate::peer::pairing::check_invitation;
use crate::{ChainError, ChainPeer, EndpointKey, EndpointPublicKey, PairingInvitation};

#[path = "backup.rs"]
mod backup;

#[path = "runtime.rs"]
mod runtime;
use runtime::RegisteredFilesystem;
pub use runtime::{FilesystemRegistration, NativeChainPeer};

const FORMAT: u8 = 2;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    client: Uuid,
    revision: u64,
    chain: Uuid,
    protocol: String,
    endpoint: EndpointId,
    key_reference: Uuid,
    acl: BTreeMap<EndpointId, bool>,
}

struct TrustFile {
    path: PathBuf,
    _lock: File,
}

impl TrustFile {
    fn lock(root: &Path) -> Result<Self, NativeChainError> {
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("chain-trust.lock"))
            .map_err(unavailable)?;
        lock.try_lock().map_err(unavailable)?;
        Ok(Self {
            path: root.join("chain-trust.json"),
            _lock: lock,
        })
    }

    fn require_empty(&self) -> Result<(), NativeChainError> {
        match self.path.symlink_metadata() {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            _ => Err(NativeChainError::TrustUnavailable),
        }
    }

    fn load(&self) -> Result<Record, NativeChainError> {
        let file = File::open(&self.path).map_err(unavailable)?;
        let record: Record = serde_json::from_reader(BufReader::new(file)).map_err(unavailable)?;
        if record.version != FORMAT || record.acl.contains_key(&record.endpoint) {
            return Err(NativeChainError::TrustUnavailable);
        }
        Ok(record)
    }

    fn replace(&self, record: &Record) -> Result<(), NativeChainError> {
        let mut file = NamedTempFile::new_in(self.parent()).map_err(unavailable)?;
        serde_json::to_writer(file.as_file_mut(), record).map_err(unavailable)?;
        file.as_file().sync_all().map_err(unavailable)?;
        file.persist(&self.path).map_err(unavailable)?;
        Ok(())
    }

    fn parent(&self) -> &Path {
        self.path.parent().expect("trust file has a parent")
    }

    fn sync_directory(&self) -> Result<(), NativeChainError> {
        #[cfg(unix)]
        File::open(self.parent())
            .and_then(|parent| parent.sync_all())
            .map_err(unavailable)?;
        Ok(())
    }
}

/// Local Chain identity and ACL. One owner may open a trust directory at a time.
/// Key material is held by the platform credential store, not the trust file.
pub struct NativeChainTrust {
    peer: ChainPeer,
    filesystems: BTreeMap<Uuid, RegisteredFilesystem>,
    kv: runtime::KvStores,
    secret: Option<SecretKey>,
    allowed: EndpointIdStore,
    file: TrustFile,
    record: Mutex<Record>,
}

impl Debug for NativeChainTrust {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeChainTrust").finish_non_exhaustive()
    }
}

impl NativeChainTrust {
    /// Creates trust in an existing, dedicated local directory.
    ///
    /// # Errors
    /// Fails if trust already exists or identity or trust cannot be persisted.
    pub fn create(
        root: &Path,
        secrets: &SecretStore,
        chain: Uuid,
        protocol: &str,
    ) -> Result<Self, NativeChainError> {
        let file = TrustFile::lock(root)?;
        file.require_empty()?;
        let seed = new_seed()?;
        let record = Record {
            version: FORMAT,
            client: Uuid::new_v4(),
            revision: 1,
            chain,
            protocol: protocol.into(),
            endpoint: SecretKey::from_bytes(&seed).public(),
            key_reference: Uuid::new_v4(),
            acl: BTreeMap::new(),
        };
        Self::save_identity(file, record, secrets, &seed)
    }

    /// Restores the existing local identity and ACL without using the network.
    ///
    /// # Errors
    /// Fails if trust is unavailable or its credential is absent or mismatched.
    pub fn open(root: &Path, secrets: &SecretStore) -> Result<Self, NativeChainError> {
        let file = TrustFile::lock(root)?;
        let record = file.load()?;
        let bytes = Zeroizing::new(
            secrets
                .load(&record.key_reference.to_string())
                .map_err(unavailable)?
                .ok_or(NativeChainError::TrustUnavailable)?,
        );
        let seed = bytes.as_slice().try_into().map_err(unavailable)?;
        Self::from_record(file, record, seed)
    }

    /// Deliberately replaces a lost identity while retaining this client's ACL.
    /// Peers must independently approve the new public key.
    ///
    /// # Errors
    /// Fails if the trust record cannot be read or the replacement cannot be saved.
    pub fn recover(root: &Path, secrets: &SecretStore) -> Result<Self, NativeChainError> {
        let file = TrustFile::lock(root)?;
        let mut record = file.load()?;
        let seed = new_seed()?;
        record.revision = next_revision(record.revision)?;
        record.endpoint = SecretKey::from_bytes(&seed).public();
        record.key_reference = Uuid::new_v4();
        Self::save_identity(file, record, secrets, &seed)
    }

    fn save_identity(
        file: TrustFile,
        record: Record,
        secrets: &SecretStore,
        seed: &[u8; 32],
    ) -> Result<Self, NativeChainError> {
        let trust = Self::from_record(file, record, seed)?;
        let record = trust.record.lock().expect("trust lock");
        let reference = record.key_reference.to_string();
        secrets.store(&reference, seed).map_err(unavailable)?;
        if let Err(error) = trust.file.replace(&record) {
            let _ = secrets.delete(&reference);
            return Err(error);
        }
        trust.file.sync_directory()?;
        drop(record);
        Ok(trust)
    }

    fn from_record(
        file: TrustFile,
        record: Record,
        seed: &[u8; 32],
    ) -> Result<Self, NativeChainError> {
        let secret = SecretKey::from_bytes(seed);
        let peer = ChainPeer::new(record.chain, &record.protocol, EndpointKey::from_seed(seed))?;
        if secret.public() != record.endpoint || secret.public().as_bytes() != &peer.public_key() {
            return Err(NativeChainError::TrustUnavailable);
        }
        let allowed = EndpointIdStore::new();
        for (&key, &active) in &record.acl {
            if active {
                peer.approve(*key.as_bytes())?;
                let _ = allowed.add(key);
            } else {
                verifying_key(*key.as_bytes())?;
            }
        }
        Ok(Self {
            peer,
            filesystems: BTreeMap::new(),
            kv: runtime::KvStores::default(),
            secret: Some(secret),
            allowed,
            file,
            record: Mutex::new(record),
        })
    }

    #[must_use]
    pub const fn chain(&self) -> Uuid {
        self.peer.chain
    }

    #[must_use]
    pub fn public_key(&self) -> EndpointPublicKey {
        self.peer.public_key()
    }

    /// Returns `Some(true)` for approved keys and `Some(false)` for revoked keys.
    ///
    /// # Panics
    /// Panics if the trust lock is poisoned.
    #[must_use]
    pub fn peer_state(&self, peer: EndpointPublicKey) -> Option<bool> {
        let key = EndpointId::from_bytes(&peer).ok()?;
        self.record
            .lock()
            .expect("trust lock")
            .acl
            .get(&key)
            .copied()
    }

    /// Creates a public invitation without changing local trust.
    ///
    /// # Errors
    /// Fails if the rendezvous URL, expiry, or randomness is unavailable or invalid.
    pub fn invite(
        &self,
        rendezvous: Option<&str>,
        lifetime: Duration,
    ) -> Result<PairingInvitation, ChainError> {
        self.peer.invite(rendezvous, lifetime)
    }

    /// Persists explicit local approval of an independently verified inviter.
    ///
    /// # Errors
    /// Fails if the invitation is invalid for this Chain or trust cannot be saved.
    pub fn approve_invitation(
        &self,
        invitation: &PairingInvitation,
    ) -> Result<(), NativeChainError> {
        check_invitation(&self.peer, invitation)?;
        self.approve(invitation.inviter())
    }

    /// Persists explicit approval for an independently verified key.
    ///
    /// # Errors
    /// Fails if the key is invalid or the change cannot be persisted.
    pub fn approve(&self, peer: EndpointPublicKey) -> Result<(), NativeChainError> {
        self.set_active(peer, true)
    }

    /// Persists revocation and cancels pending work under the old approval.
    ///
    /// # Errors
    /// Fails if the key is invalid or the change cannot be persisted.
    pub fn revoke(&self, peer: EndpointPublicKey) -> Result<(), NativeChainError> {
        self.set_active(peer, false)
    }

    /// Registers an application-trusted database for routine SQL exchange.
    ///
    /// # Errors
    /// Rejects duplicate store IDs.
    pub fn register_sql(&mut self, id: Uuid, database: Database) -> Result<(), ChainError> {
        self.peer.register_sql(id, database)
    }

    /// Uses the retained Endpoint and ACL for one WebRTC SQL exchange.
    /// An Iroh listener is not required.
    ///
    /// # Errors
    /// Returns the same errors as [`ChainPeer::synchronize_webrtc_sql`].
    #[cfg(feature = "webrtc-native")]
    pub async fn synchronize_webrtc_sql(
        &self,
        client: &RendezvousClient,
        remote: EndpointPublicKey,
        store: Uuid,
        ice: IceConfig,
    ) -> Result<(), ChainError> {
        self.peer
            .synchronize_webrtc_sql(client, remote, store, ice)
            .await
    }

    fn set_active(&self, peer: EndpointPublicKey, active: bool) -> Result<(), NativeChainError> {
        verifying_key(peer)?;
        let key = EndpointId::from_bytes(&peer).map_err(unavailable)?;
        if peer == self.public_key() {
            return Err(ChainError::Denied.into());
        }
        let mut record = self.record.lock().expect("trust lock");
        let previous = record.acl.get(&key).copied();
        if previous == Some(active) {
            return self.file.sync_directory();
        }
        record.revision = next_revision(record.revision)?;
        record.acl.insert(key, active);
        if let Err(error) = self.file.replace(&record) {
            record.revision -= 1;
            if let Some(previous) = previous {
                record.acl.insert(key, previous);
            } else {
                record.acl.remove(&key);
            }
            return Err(error);
        }
        if active {
            self.peer.approve(peer)?;
            let _ = self.allowed.add(key);
        } else {
            self.peer.revoke(peer);
            let _ = self.allowed.remove(key);
        }
        drop(record);
        self.file.sync_directory()
    }
}

fn new_seed() -> Result<Zeroizing<[u8; 32]>, ChainError> {
    let mut seed = Zeroizing::new([0; 32]);
    getrandom::fill(&mut *seed).map_err(|_error| ChainError::Randomness)?;
    Ok(seed)
}

fn unavailable<E>(_error: E) -> NativeChainError {
    NativeChainError::TrustUnavailable
}

fn next_revision(revision: u64) -> Result<u64, NativeChainError> {
    revision
        .checked_add(1)
        .ok_or(NativeChainError::TrustUnavailable)
}
