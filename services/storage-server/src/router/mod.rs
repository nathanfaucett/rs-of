mod filesystem_sync;
mod grants;
mod native_policy;
pub mod openapi;
pub mod openapi_router;
pub mod public_metadata;
pub mod residency;
pub mod resource_access;
pub mod resources;
pub mod routes;
mod selections;
pub mod state;
pub mod storage_authorization;
pub mod storage_socket;

pub use openapi_router::{health_routes, openapi_document, openapi_router};
pub use public_metadata::public_metadata_router;
pub use resources::{local_resources, resource_router};
pub use state::RouterState;
pub use storage_authorization::{
    StorageAuthorization, StorageAuthorizationError, authorize_storage_token,
    scoped_file_system_socket_authorizer, scoped_file_system_socket_router,
};
pub use storage_socket::{
    StorageSocketAccess, StorageSocketAuthorizationError, StorageSocketAuthorizer, storage_router,
};
