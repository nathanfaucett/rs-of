#[cfg(any(feature = "native", feature = "browser"))]
use of_model::storage::database_resource::DatabaseResource;

pub use of_model::storage::sdk::{
    DatabaseId, DatabaseInfo, FilesystemId, FilesystemInfo, KvStoreId, KvStoreInfo, ResourceId,
};

#[cfg(any(feature = "native", feature = "browser"))]
pub fn kv_info(resource: DatabaseResource, application_id: String) -> KvStoreInfo {
    KvStoreInfo {
        id: resource.id.into(),
        name: resource.name.unwrap_or_default(),
        application_id,
    }
}
