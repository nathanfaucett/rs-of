use std::fmt::{self, Debug, Formatter};

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use ofdb_sql::history::PROTOCOL_VERSION;
use ofdb_sql::{SyncRole, SyncTransport};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::ChainError;

const DOMAIN: &[u8] = b"of-chain/admission\x01";
pub const MAX_PROTOCOL_BYTES: usize = 128;
pub type EndpointPublicKey = [u8; 32];

/// Local signing identity. Only the public key can be exported.
pub struct EndpointKey(SigningKey);

impl Debug for EndpointKey {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("EndpointKey").finish_non_exhaustive()
    }
}

impl EndpointKey {
    /// Generates a signing identity from system randomness.
    ///
    /// # Errors
    /// Returns an error if system randomness is unavailable.
    pub fn generate() -> Result<Self, ChainError> {
        let mut seed = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *seed).map_err(|_error| ChainError::Randomness)?;
        Ok(Self(SigningKey::from_bytes(&seed)))
    }

    /// Restores an Endpoint from a caller-protected seed.
    #[must_use]
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(seed))
    }

    #[must_use]
    pub fn public_key(&self) -> EndpointPublicKey {
        self.0.verifying_key().to_bytes()
    }
}

#[cfg(all(
    feature = "native",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
pub fn sign(key: &EndpointKey, message: &[u8]) -> [u8; 64] {
    key.0.sign(message).to_bytes()
}

/// One confidential, integrity-protected, ordered, single-use channel.
///
/// Bound incoming frames before allocation (at most SQL's `MAX_MESSAGE_BYTES`)
/// and bound queued bytes. Dropping the handle must close or reset the channel.
pub trait ChainTransport: SyncTransport + platform::MaybeSend {
    /// Returns the same binding to both ends, derived locally from this channel's
    /// security context and unique to this session. Do not accept it from a peer
    /// frame or use a public room ID, address, or constant.
    fn channel_binding(&self) -> [u8; 32];

    /// Allows a buffered transport to finish delivery before the owned handle closes.
    fn finish(
        &mut self,
        _role: SyncRole,
    ) -> impl Future<Output = Result<(), Self::Error>> + platform::MaybeSend {
        async { Ok(()) }
    }
}

pub fn verifying_key(key: EndpointPublicKey) -> Result<VerifyingKey, ChainError> {
    let key = VerifyingKey::from_bytes(&key).map_err(|_error| ChainError::Denied)?;
    if key.is_weak() {
        return Err(ChainError::Denied);
    }
    Ok(key)
}

pub async fn authenticate<T: ChainTransport>(
    wire: &mut T,
    role: SyncRole,
    chain: Uuid,
    protocol: &str,
    local: &EndpointKey,
    remote: &VerifyingKey,
) -> Result<(), ChainError> {
    let binding = wire.channel_binding();
    let mut nonce = [0; 32];
    getrandom::fill(&mut nonce).map_err(|_error| ChainError::Randomness)?;
    let mut hello = Vec::from(DOMAIN);
    hello.extend_from_slice(chain.as_bytes());
    let length = u16::try_from(protocol.len()).expect("bounded application protocol length");
    hello.extend_from_slice(&length.to_be_bytes());
    hello.extend_from_slice(protocol.as_bytes());
    let prefix_len = hello.len();
    hello.extend_from_slice(&local.public_key());
    hello.extend_from_slice(&nonce);

    if role == SyncRole::Initiator {
        send(wire, hello.clone()).await?;
    }
    let peer_hello = receive(wire).await?;
    if peer_hello.len() != hello.len()
        || peer_hello[..prefix_len] != hello[..prefix_len]
        || peer_hello[prefix_len..prefix_len + 32] != remote.to_bytes()
    {
        return Err(ChainError::Denied);
    }
    if role == SyncRole::Responder {
        send(wire, hello.clone()).await?;
    }

    // Order the identities/nonces once; distinct role bytes prevent reflection.
    let (first, second, local_role, peer_role) = match role {
        SyncRole::Initiator => (&hello, &peer_hello, 0, 1),
        SyncRole::Responder => (&peer_hello, &hello, 1, 0),
    };
    let mut transcript = first.clone();
    transcript.extend_from_slice(&binding);
    transcript.extend_from_slice(&second[prefix_len..]);
    transcript.push(local_role);
    let proof = local.0.sign(&transcript).to_bytes().to_vec();
    if role == SyncRole::Initiator {
        send(wire, proof.clone()).await?;
    }
    let signature = receive(wire).await?;
    let signature = Signature::from_slice(&signature).map_err(|_error| ChainError::Denied)?;
    *transcript.last_mut().expect("transcript contains role") = peer_role;
    remote
        .verify_strict(&transcript, &signature)
        .map_err(|_error| ChainError::Denied)?;
    if role == SyncRole::Responder {
        send(wire, proof).await?;
    }
    Ok(())
}

pub async fn attach_sql<T: ChainTransport>(
    wire: &mut T,
    role: SyncRole,
    id: Uuid,
) -> Result<(), ChainError> {
    let attachment = sql_attachment(id);
    if role == SyncRole::Initiator {
        send(wire, attachment.clone()).await?;
    }
    if receive(wire).await? != attachment {
        return Err(ChainError::Denied);
    }
    if role == SyncRole::Responder {
        send(wire, attachment).await?;
    }
    Ok(())
}

fn sql_attachment(id: Uuid) -> Vec<u8> {
    let mut attachment = b"of-chain/sql\x01".to_vec();
    attachment.extend_from_slice(&PROTOCOL_VERSION.to_be_bytes());
    attachment.extend_from_slice(id.as_bytes());
    attachment
}

pub async fn receive_sql<T: ChainTransport>(wire: &mut T) -> Result<Uuid, ChainError> {
    let attachment = receive(wire).await?;
    let split = attachment.len().checked_sub(16).ok_or(ChainError::Denied)?;
    let id = Uuid::from_slice(&attachment[split..]).map_err(|_error| ChainError::Denied)?;
    if attachment != sql_attachment(id) {
        return Err(ChainError::Denied);
    }
    Ok(id)
}

pub async fn accept_sql<T: ChainTransport>(wire: &mut T, id: Uuid) -> Result<(), ChainError> {
    send(wire, sql_attachment(id)).await
}

async fn send<T: ChainTransport>(wire: &mut T, frame: Vec<u8>) -> Result<(), ChainError> {
    wire.send(frame).await.map_err(|_error| ChainError::Denied)
}

async fn receive<T: ChainTransport>(wire: &mut T) -> Result<Vec<u8>, ChainError> {
    wire.receive().await.map_err(|_error| ChainError::Denied)
}
