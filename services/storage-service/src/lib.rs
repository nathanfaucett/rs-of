// Shorter namespace aliases for use within this crate
pub use file_system as fs;
pub use of_model as model;
pub use ofdb_kv as db_kv;
pub use ofdb_sql as db_sql;

pub mod database_catalog;
pub mod database_runtime;
mod local_copy;
mod persistence;
mod replica_root;
mod resource_grants;
mod resource_owner;
pub mod scoped_file_system;
pub mod selection_catalog;
pub mod service;

pub use database_catalog::{DatabaseCatalog, DatabaseId, DatabaseResource};
pub use database_runtime::DatabaseRuntime;
pub use file_system::{FileSystemId, FileSystemResource};
pub use of_model::storage::contract::{StorageErrorCode, StorageRequest, StorageResponse};
pub use of_model::storage::namespace::StorageNamespace;
pub use persistence::{error as persistence_error, run as persistence_run};
pub use resource_grants::{
    GrantState, MAX_WRAPPED_KEY_BYTES, MemberRole, ResourceGrant, ResourceGrants,
};
pub use resource_owner::ResourceOwner;
pub use scoped_file_system::{ScopedFileSystem, ScopedFileSystemRuntime};
pub use selection_catalog::SelectionCatalog;
pub use service::{ScopedStorageService, StorageService, StorageServiceError};
