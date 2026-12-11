//! Direct Chain synchronization for SQL, KV, and native filesystems.
#![forbid(unsafe_code)]

mod admission;
#[cfg(feature = "kv")]
mod kv;
mod peer;
#[cfg(all(
    feature = "native",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
pub mod rendezvous;
#[cfg(any(
    all(feature = "native-replica", not(target_arch = "wasm32")),
    all(feature = "webrtc-browser", target_arch = "wasm32")
))]
mod replica_wire;
#[cfg(feature = "webrtc")]
pub mod webrtc;
#[cfg(any(feature = "native", feature = "webrtc"))]
mod webrtc_signal;

pub use admission::{ChainTransport, EndpointKey, EndpointPublicKey};
pub use ofdb_sql::SyncTransport;
pub use peer::{ChainError, ChainPeer, PairingInvitation};
pub use uuid::Uuid;

#[cfg(all(
    feature = "native",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
pub use peer::native::{
    FilesystemRegistration, NativeChainError, NativeChainPeer, NativeChainTrust, SecretStore,
};
