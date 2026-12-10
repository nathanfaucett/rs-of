//! Direct Chain SQL synchronization for application-trusted stores.
#![forbid(unsafe_code)]

mod admission;
mod peer;
#[cfg(all(feature = "native-replica", not(target_arch = "wasm32")))]
mod replica_wire;

pub use admission::{ChainTransport, EndpointKey, EndpointPublicKey};
pub use ofdb_sql::SyncTransport;
pub use peer::{ChainError, ChainPeer};
pub use uuid::Uuid;
