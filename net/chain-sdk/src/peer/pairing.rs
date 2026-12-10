use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use url::Url;
use uuid::{Uuid, Version};

use crate::admission::{MAX_PROTOCOL_BYTES, verifying_key};
use crate::{ChainError, ChainPeer, EndpointPublicKey};

const VERSION: u8 = 1;
const MAX_URL: usize = 256;
const MAX_INVITATION: usize = 4096;

/// Public pairing data. Receiving or decoding it does not grant access or
/// authenticate its sender. Verify the inviter out of band before approval.
#[derive(Clone, Debug)]
pub struct PairingInvitation(Invitation);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Invitation {
    version: u8,
    chain: Uuid,
    protocol: String,
    rendezvous: Option<String>,
    inviter: EndpointPublicKey,
    expires_at: u64,
    nonce: [u8; 32],
}

impl PairingInvitation {
    /// Encodes only public invitation data as bounded v1 JSON.
    ///
    /// # Errors
    /// Fails if the invitation cannot be encoded within the format limit.
    pub fn encode(&self) -> Result<String, ChainError> {
        let encoded = serde_json::to_string(&self.0).map_err(|_error| ChainError::Denied)?;
        if encoded.len() > MAX_INVITATION {
            return Err(ChainError::Denied);
        }
        Ok(encoded)
    }

    /// Decodes a public invitation without enrolling its key.
    ///
    /// # Errors
    /// Rejects invalid, unsupported, oversized, or expired invitations.
    pub fn decode(encoded: &str) -> Result<Self, ChainError> {
        if encoded.len() > MAX_INVITATION {
            return Err(ChainError::Denied);
        }
        let invite: Invitation =
            serde_json::from_str(encoded).map_err(|_error| ChainError::Denied)?;
        if invite.version != VERSION
            || invite.chain.get_version() != Some(Version::Random)
            || invite.protocol.is_empty()
            || invite.protocol.len() > MAX_PROTOCOL_BYTES
            || unix_seconds()? >= invite.expires_at
        {
            return Err(ChainError::Denied);
        }
        verifying_key(invite.inviter)?;
        check_rendezvous(invite.rendezvous.as_deref())?;
        Ok(Self(invite))
    }

    #[must_use]
    pub const fn chain(&self) -> Uuid {
        self.0.chain
    }

    #[must_use]
    pub fn protocol(&self) -> &str {
        &self.0.protocol
    }

    #[must_use]
    pub fn rendezvous(&self) -> Option<&str> {
        self.0.rendezvous.as_deref()
    }

    #[must_use]
    pub const fn inviter(&self) -> EndpointPublicKey {
        self.0.inviter
    }
}

impl ChainPeer {
    /// Creates a public invitation. Supply only a public rendezvous base URL,
    /// without credentials or secrets. No local or remote ACL is updated.
    ///
    /// # Errors
    /// Fails for an invalid URL, invalid expiry, or unavailable randomness.
    pub fn invite(
        &self,
        rendezvous: Option<&str>,
        lifetime: Duration,
    ) -> Result<PairingInvitation, ChainError> {
        check_rendezvous(rendezvous)?;
        let seconds = lifetime.as_secs();
        if seconds == 0 {
            return Err(ChainError::Denied);
        }
        let expires_at = unix_seconds()?
            .checked_add(seconds)
            .ok_or(ChainError::Denied)?;
        let mut nonce = [0; 32];
        getrandom::fill(&mut nonce).map_err(|_error| ChainError::Randomness)?;
        Ok(PairingInvitation(Invitation {
            version: VERSION,
            chain: self.chain,
            protocol: self.protocol.clone(),
            rendezvous: rendezvous.map(str::to_owned),
            inviter: self.public_key(),
            expires_at,
            nonce,
        }))
    }

    /// Explicitly approves an inviter whose identity has been verified out of band.
    ///
    /// # Errors
    /// Rejects a different Chain or protocol, an expired invitation, or the local key.
    pub fn approve_invitation(&self, invitation: &PairingInvitation) -> Result<(), ChainError> {
        check_invitation(self, invitation)?;
        self.approve(invitation.inviter())
    }
}

pub fn check_invitation(
    peer: &ChainPeer,
    invitation: &PairingInvitation,
) -> Result<(), ChainError> {
    if invitation.chain() != peer.chain
        || invitation.protocol() != peer.protocol
        || unix_seconds()? >= invitation.0.expires_at
    {
        return Err(ChainError::Denied);
    }
    Ok(())
}

fn unix_seconds() -> Result<u64, ChainError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|now| now.as_secs())
        .map_err(|_error| ChainError::Denied)
}

fn check_rendezvous(url: Option<&str>) -> Result<(), ChainError> {
    let Some(url) = url else {
        return Ok(());
    };
    if url.len() > MAX_URL {
        return Err(ChainError::Denied);
    }
    let url = Url::parse(url).map_err(|_error| ChainError::Denied)?;
    if !matches!(url.scheme(), "https" | "wss")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(ChainError::Denied);
    }
    Ok(())
}
