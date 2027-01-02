#![forbid(unsafe_code)]
#![allow(
    clippy::missing_errors_doc,
    reason = "Many public functions return Result; adding # Errors sections would be verbose"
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
    clippy::absolute_paths,
    reason = "Absolute paths are used for clarity in some test and independent modules"
)]

mod hosted_control_plane;
mod management_permission_client;
mod replica_storage;

pub use hosted_control_plane::HostedControlPlane;
pub use management_permission_client::{
    ManagementPermissionClient, ManagementPermissionConfig, PermissionToken, PermissionTokenFuture,
    PermissionTokenIssuer,
};
pub use replica_storage::ReplicaStorage;
