#![forbid(unsafe_code)]
// Clippy lints that are difficult to fix in this crate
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
extern crate ofdb_sync;

// Shorter namespace aliases for use within this crate
pub use file_system as fs;
pub use of_model as model;
pub use ofdb_kv as db_kv;
pub use ofdb_sql as db_sql;

#[cfg(feature = "cli")]
pub mod cli;
mod config;

#[cfg(feature = "network")]
mod data_protocol;
#[cfg(feature = "network")]
mod database_protocol;
#[cfg(feature = "network")]
mod database_sessions;
mod device_client;
#[cfg(all(test, feature = "network"))]
mod execution_test_support;
#[cfg(feature = "network")]
mod filesystem_residency;
#[cfg(feature = "network")]
mod filesystem_transport;
mod idp_client;
#[cfg(all(unix, feature = "independent"))]
mod independent_create;
#[cfg(all(unix, feature = "independent"))]
mod independent_reset;
#[cfg(feature = "network")]
pub mod joined_replication;
#[cfg(all(test, feature = "network"))]
mod load_log_test_support;
#[cfg(feature = "network")]
mod local_replication_authorizer;
#[cfg(feature = "network")]
mod peer_checkpoint;
#[cfg(feature = "network")]
mod provisioning;
mod replica_readiness;
#[cfg(feature = "network")]
mod replication_admission;
#[cfg(feature = "network")]
mod replication_runtime;
pub mod router;
#[cfg(feature = "network")]
pub mod runtime;
#[cfg(all(unix, feature = "independent"))]
mod startup;
#[cfg(feature = "network")]
mod storage_protocol;
#[cfg(feature = "sync")]
mod sync;

#[cfg(feature = "cli")]
pub use cli::run;
pub use config::AppConfig;

#[cfg(feature = "network")]
pub use data_protocol::DataProtocolHandler;
#[cfg(feature = "network")]
pub use db::DatabaseTransport;
pub use device_client::DeviceClient;
pub use idp_client::{IdpClient, IdpIntrospectionError};
#[cfg(all(unix, feature = "independent"))]
pub use independent_create::{run_owner_setup, serve_independent_create};
#[cfg(all(unix, feature = "independent"))]
pub use independent_reset::reset_independent;

pub use router::{
    RouterState, StorageSocketAccess, StorageSocketAuthorizationError, StorageSocketAuthorizer,
    resource_router, storage_router,
};
pub use router::{
    StorageAuthorization, StorageAuthorizationError, authorize_storage_token,
    scoped_file_system_socket_authorizer, scoped_file_system_socket_router,
};
pub use router::{health_routes, openapi_document, openapi_router, public_metadata_router};
#[cfg(feature = "network")]
pub use runtime::{
    StorageRuntime, build_http_runtime, build_local_runtime, build_local_runtime_with_management,
    build_runtime, build_shared_http_runtime, build_shared_http_runtime_with_server,
};
#[cfg(all(unix, feature = "independent"))]
pub use startup::prepare_setup;
#[cfg(feature = "sync")]
pub use sync::{SyncState, sync_router};

mod sync_limits;
