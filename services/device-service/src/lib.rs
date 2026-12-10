#![cfg_attr(not(feature = "std"), no_std)]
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

extern crate alloc;

// Shorter namespace aliases for use within this crate
#[cfg(feature = "std")]
pub use of_model as model;
#[cfg(feature = "ofdb")]
pub use ofdb_kv as db_kv;
#[cfg(feature = "ofdb")]
pub use ofdb_sql as db_sql;

pub use of_model::device::contract::DeviceState;
pub use of_model::device::contract::{
    ApprovedDeviceEndpoints, DeviceApprovalRequest, DeviceEndpointIdentity, DeviceEnrollment,
    DeviceEnrollmentRequest, DeviceInfo, DevicePairingApprovalPayload,
    DevicePairingApprovalRequest, DevicePairingRequest, DeviceSelfRevocationRequest, TrustedDevice,
    UpdateDeviceRequest,
};
pub use of_model::device::device::Device;

#[cfg(feature = "ofdb")]
pub mod ofdb;

#[cfg(feature = "std")]
mod device_enrollment;
#[cfg(feature = "std")]
mod device_identity;
pub mod device_repo;
#[cfg(feature = "std")]
pub mod hosted_control_plane;
#[cfg(feature = "std")]
mod replica_storage;

#[cfg(feature = "std")]
pub use device_enrollment::DeviceEnrollmentService;
#[cfg(feature = "std")]
pub use device_identity::{
    DeviceIdentity, delete as delete_device_identity,
    identity_from_server as device_identity_from_server, open as open_device_identity,
    open_with_allowlist as open_device_identity_with_allowlist,
};
pub use device_repo::DeviceRepo;
#[cfg(feature = "std")]
pub use hosted_control_plane::HostedControlPlane;
pub use of_model::device_error::{DeviceError, DeviceResult};
#[cfg(feature = "std")]
pub use replica_storage::ReplicaStorage;

#[cfg(feature = "ofdb")]
pub mod security_candidates;
#[cfg(feature = "ofdb")]
mod sync_validation_direction;

#[cfg(feature = "ofdb")]
pub mod security_policy;
mod security_sync;
pub use security_sync::{PUBLIC_DEVICE_TABLES, permits_device_table, public_device_columns};

#[cfg(all(test, feature = "ofdb"))]
mod security_protocol_contract_tests;

#[cfg(feature = "ofdb")]
pub mod security_protocol;
