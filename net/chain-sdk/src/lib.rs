//! Ephemeral direct SQL synchronization for application-trusted stores.
#![forbid(unsafe_code)]

mod admission;
mod peer;

pub use admission::{ChainTransport, EndpointKey, EndpointPublicKey};
pub use ofdb_sql::SyncTransport;
pub use peer::{ChainError, ChainPeer};
pub use uuid::Uuid;
