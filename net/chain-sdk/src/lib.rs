//! Direct SQL synchronization for application-trusted stores.
#![forbid(unsafe_code)]

mod admission;
mod peer;

pub use admission::{ChainTransport, EndpointKey, EndpointPublicKey};
pub use ofdb_sql::SyncTransport;
pub use peer::{ChainError, ChainPeer, PairingInvitation};
pub use uuid::Uuid;

#[cfg(all(
    feature = "native",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
pub use peer::native::{NativeChainError, NativeChainPeer, NativeChainTrust, SecretStore};
