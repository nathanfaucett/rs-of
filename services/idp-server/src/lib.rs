#![forbid(unsafe_code)]
#![cfg_attr(test, recursion_limit = "256")]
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
#![allow(
    unused_results,
    reason = "Return values are intentionally ignored in some cases"
)]
#![allow(
    clippy::arithmetic_side_effects,
    reason = "Bit operations are intentional"
)]

// Shorter namespace aliases for use within this crate
pub use device_service as device;
pub use device_service::db_kv;
pub use device_service::db_sql;
pub use of_model as model;

#[cfg(feature = "cli")]
pub mod cli;
mod config;
#[cfg(all(unix, feature = "cli"))]
mod startup;
#[cfg(all(unix, feature = "cli"))]
pub use startup::prepare_setup;

mod management_owner;
mod management_permission_client;
mod native_oauth2_service;
mod private_keys;
pub use private_keys::{
    SIGNING_SECRET, private_key_repo, read_signing_secret, setup_signing_secret, signing_secret,
};
mod signing_operations;
pub use signing_operations::{SigningDeployment, replace_lost_signing_secret, rewrap_signing_keys};

mod node_provisioning;
#[cfg(test)]
mod node_provisioning_tests;
#[cfg(feature = "test-fixtures")]
#[path = "../tests/support/seeded_fixture.rs"]
mod seeded_fixture;

#[cfg(test)]
mod owner_test_fixture;
#[cfg(test)]
mod permission_evaluation_tests;
mod provisioning;
mod router;
mod runtime;

mod storage_owner;

#[cfg(all(unix, feature = "independent"))]
mod independent_create;
#[cfg(all(unix, feature = "independent"))]
mod independent_identity;
#[cfg(all(unix, feature = "independent"))]
mod independent_reset;

#[cfg(feature = "cli")]
pub use cli::run;
pub use config::{AppConfig, ManagementPermissionConfig};

#[cfg(all(unix, feature = "independent"))]
pub use independent_create::{run_owner_setup, serve_independent_create};
#[cfg(all(unix, feature = "independent"))]
pub use independent_reset::reset_independent;
pub use management_owner::{active_management_user, authorize_management_bearer};
pub use management_permission_client::{
    ManagementPermissionClient, PermissionToken, PermissionTokenFuture, PermissionTokenIssuer,
};

pub use provisioning::{OwnerProvisioner, ensure_initial_signer, open_local_identity_database};
pub use router::{
    RouterState, authorize_bearer, health_routes, openapi_document, openapi_router,
    public_metadata_router,
};
pub use runtime::{
    IdpRuntime, build_oauth_runtime, build_runtime, build_state_with_keys, identity_client,
};

#[cfg(feature = "test-fixtures")]
pub use seeded_fixture::{build_seeded_router, build_seeded_router_with_management_application};

pub mod local_provisioning;
pub use server_common::LocalTls;
