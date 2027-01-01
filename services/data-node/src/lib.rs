#![forbid(unsafe_code)]
#![allow(
    clippy::missing_errors_doc,
    reason = "Many public functions return Result; adding # Errors sections would be verbose"
)]
#![allow(
    clippy::large_futures,
    reason = "Async functions with complex state machines are common; Box::pin adds complexity"
)]
#![allow(
    clippy::missing_panics_doc,
    reason = "Functions with expect() calls are intentional for validated preconditions"
)]
#![allow(
    clippy::too_many_lines,
    reason = "Some functions are complex by design; refactoring would reduce clarity"
)]
#![allow(
    clippy::manual_let_else,
    reason = "Pattern matching is clearer than let...else in some cases"
)]
#![allow(
    clippy::map_err_ignore,
    reason = "Error context is added at higher levels; some errors are intentionally discarded"
)]
#![allow(
    clippy::clone_on_ref_ptr,
    reason = "Arc::clone is explicit but .clone() is idiomatic in some contexts"
)]
#![allow(
    clippy::absolute_paths,
    reason = "Absolute paths are used for clarity in some test and independent modules"
)]
#![allow(
    missing_debug_implementations,
    reason = "Some types intentionally don't implement Debug for security/privacy"
)]
#![allow(
    clippy::struct_excessive_bools,
    reason = "Multiple boolean flags are needed for configuration"
)]
#![allow(
    clippy::redundant_clone,
    reason = "Explicit clones clarify ownership in some cases"
)]
#![allow(
    clippy::unused_self,
    reason = "Methods may not use self but are part of a trait interface"
)]
#![allow(
    clippy::must_use_candidate,
    reason = "Return values are intentionally ignored in some builder patterns"
)]
#![allow(
    let_underscore_drop,
    reason = "Temporary drops are intentional for RAII guards"
)]
#![allow(
    clippy::field_reassign_with_default,
    reason = "Field order in struct constructors may differ for readability"
)]
#![allow(
    clippy::clone_on_copy,
    reason = "Clone on Copy types is explicit but sometimes used for clarity"
)]
#![allow(
    clippy::identity_op,
    reason = "Explicit bit operations improve readability"
)]
#![allow(
    clippy::let_underscore_must_use,
    reason = "Must-use values are intentionally ignored"
)]
mod data_protocol;
mod database_protocol;
mod database_sessions;
mod device_client;
mod device_key;
#[cfg(test)]
mod execution_test_support;
pub mod filesystem_residency;
mod filesystem_transport;
#[cfg(test)]
mod load_log_test_support;
mod local_replication_authorizer;
mod node;
mod node_group;
mod pairing;
mod peer_checkpoint;
mod replica_readiness;
mod replication_admission;
mod replication_runtime;
mod services;
mod storage_protocol;
pub mod sync_limits;

pub use data_protocol::DataProtocolHandler;
pub use device_client::DeviceClient;
pub use device_key::device_key;
pub use local_replication_authorizer::{
    DeviceReplicationPolicy, LocalReplicationAuthorizer, replica_catalog_state,
};
pub use node::{Node, run};
pub use node_group::{Member, NodeGroup};
pub use pairing::{Invite, PairingError, PendingInvite, join};
pub use replica_readiness::ExchangeTracker;
pub use replication_runtime::StorageReplicationRuntime;
pub use services::{NodeGroupClient, NodeStores, resources};
