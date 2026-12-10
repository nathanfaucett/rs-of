use std::collections::BTreeMap;
use std::path::Path;

use iroh::{EndpointId, SecretKey};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{FORMAT, NativeChainError, NativeChainTrust, Record, SecretStore, TrustFile};
use super::{new_seed, next_revision, unavailable};

const DOMAIN: &[u8] = b"of-chain/trust-backup/1";
const MAX_BYTES: usize = 60 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    client: Uuid,
    revision: u64,
    chain: Uuid,
    protocol: String,
    endpoint: EndpointId,
    acl: BTreeMap<EndpointId, bool>,
}

impl NativeChainTrust {
    /// Returns this client's stable backup ID and local revision. Retain this
    /// checkpoint outside the Service Node to detect older copies on restore.
    ///
    /// # Panics
    /// Panics if the trust lock is poisoned.
    #[must_use]
    pub fn backup_checkpoint(&self) -> (Uuid, u64) {
        let record = self.record.lock().expect("trust lock");
        (record.client, record.revision)
    }

    /// Seals only this client's public trust state with a dedicated, random
    /// recovery key. Does not contact a Service Node or change local trust.
    ///
    /// # Errors
    /// Fails if encoding or encryption fails or the backup is too large.
    ///
    /// # Panics
    /// Panics if the trust lock is poisoned.
    pub fn seal_backup(&self, recovery_key: &[u8; 32]) -> Result<Vec<u8>, NativeChainError> {
        let mut nonce = [0; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(unavailable)?;
        let key = backup_key(recovery_key)?;
        let record = self.record.lock().expect("trust lock");
        let mut bytes = Zeroizing::new(
            serde_json::to_vec(&Snapshot {
                client: record.client,
                revision: record.revision,
                chain: record.chain,
                protocol: record.protocol.clone(),
                endpoint: record.endpoint,
                acl: record.acl.clone(),
            })
            .map_err(unavailable)?,
        );
        drop(record);
        let tag = key
            .seal_in_place_separate_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(DOMAIN),
                &mut bytes,
            )
            .map_err(unavailable)?;
        if NONCE_LEN + bytes.len() + tag.as_ref().len() > MAX_BYTES {
            return Err(NativeChainError::TrustUnavailable);
        }
        let mut sealed = nonce.to_vec();
        sealed.extend_from_slice(&bytes);
        sealed.extend_from_slice(tag.as_ref());
        Ok(sealed)
    }

    /// Restores a selected client backup into an empty trust directory with a
    /// fresh Endpoint identity. Peers must explicitly approve the new key.
    /// The client ID and minimum revision must come from trusted local or
    /// recovery state, not the Service Node. A zero floor cannot detect replay.
    ///
    /// # Errors
    /// Fails if authentication, identity, revision, or local persistence checks fail.
    pub fn restore_backup(
        root: &Path,
        secrets: &SecretStore,
        recovery_key: &[u8; 32],
        client: Uuid,
        minimum_revision: u64,
        sealed: &[u8],
    ) -> Result<Self, NativeChainError> {
        if sealed.len() > MAX_BYTES {
            return Err(NativeChainError::TrustUnavailable);
        }
        let (nonce, ciphertext) = sealed
            .split_first_chunk::<NONCE_LEN>()
            .ok_or(NativeChainError::TrustUnavailable)?;
        let mut bytes = Zeroizing::new(ciphertext.to_vec());
        let plaintext = backup_key(recovery_key)?
            .open_in_place(
                Nonce::assume_unique_for_key(*nonce),
                Aad::from(DOMAIN),
                &mut bytes,
            )
            .map_err(unavailable)?;
        let snapshot: Snapshot = serde_json::from_slice(plaintext).map_err(unavailable)?;
        if snapshot.client != client
            || snapshot.revision == 0
            || snapshot.revision < minimum_revision
            || snapshot.acl.contains_key(&snapshot.endpoint)
        {
            return Err(NativeChainError::TrustUnavailable);
        }
        let file = TrustFile::lock(root)?;
        file.require_empty()?;
        let seed = new_seed()?;
        let record = Record {
            version: FORMAT,
            client,
            revision: next_revision(snapshot.revision)?,
            chain: snapshot.chain,
            protocol: snapshot.protocol,
            endpoint: SecretKey::from_bytes(&seed).public(),
            key_reference: Uuid::new_v4(),
            acl: snapshot.acl,
        };
        Self::save_identity(file, record, secrets, &seed)
    }
}

fn backup_key(recovery_key: &[u8; 32]) -> Result<LessSafeKey, NativeChainError> {
    UnboundKey::new(&AES_256_GCM, recovery_key)
        .map(LessSafeKey::new)
        .map_err(unavailable)
}
