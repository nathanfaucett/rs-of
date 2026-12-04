#![allow(unused_imports)]

#[cfg(feature = "browser")]
use {
    crate::handle::kv_info,
    alloc::{string::String, vec::Vec},
    of_model::server::storage::resources::{CreateResourceRequest, DatabaseDetailResponse},
    of_model::storage::{
        database_resource::DatabaseResource,
        sdk::{
            DatabaseId, DatabaseInfo, FilesystemId, FilesystemInfo, KvStoreId, KvStoreInfo,
            ResourceId,
        },
        sdk_sync::{DeviceId, SyncResult},
        sync::SyncDirection as ClientSyncDirection,
    },
    ofdb_sql::{
        Client as SqlClient, Database as SqlDatabase, SessionConfig, SyncResult as OfdbSyncResult,
        SyncRole, SyncTransport, Transaction as SqlTransaction,
        query::{QueryParams, QueryResult},
    },
    ofdb_value::Value as OfdbValue,
    std::sync::Arc,
    storage_sync_client::{
        TokenProvider, browser::browser::BrowserSyncTransport, protocol::StoreIdentity,
    },
    uuid::Uuid,
    wasm_bindgen::JsCast,
    wasm_bindgen_futures::spawn_local,
};

#[cfg(feature = "browser")]
use crate::error::{StorageSdkError, StorageSdkResult};

/// Type alias for the token provider function.
#[cfg(feature = "browser")]
type BrowserTokenProvider = Box<
    dyn Fn() -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<String, storage_sync_client::SyncError>>>,
    >,
>;

#[cfg(feature = "browser")]
#[derive(Clone)]
pub struct StorageSdk {
    base_url: String,
    token_provider: Arc<BrowserTokenProvider>,
    application_id: String,
    user_sub: String,
    device_id: DeviceId,
}

#[cfg(feature = "browser")]
impl StorageSdk {
    /// Create a new storage SDK for browser/WASM.
    /// KV requests require the provider to return a `storage:kv` access token.
    pub fn new(
        base_url: impl Into<String>,
        token_provider: BrowserTokenProvider,
        application_id: impl Into<String>,
        user_sub: impl Into<String>,
        device_id: DeviceId,
    ) -> Self {
        Self {
            base_url: base_url.into(),
            token_provider: Arc::new(token_provider),
            application_id: application_id.into(),
            user_sub: user_sub.into(),
            device_id,
        }
    }

    async fn http_post<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        body: &impl serde::Serialize,
    ) -> StorageSdkResult<T> {
        let url = format!("{}{}", self.base_url, path);
        let token = (self.token_provider)().await?;

        let mut opts = web_sys::RequestInit::new();
        opts.method("POST");
        opts.mode(web_sys::RequestMode::Cors);

        let headers = web_sys::Headers::new()
            .map_err(|_| StorageSdkError::other("Failed to create headers"))?;
        headers
            .set("Authorization", &format!("Bearer {}", token))
            .map_err(|_| StorageSdkError::other("Failed to set auth header"))?;
        headers
            .set("Content-Type", "application/json")
            .map_err(|_| StorageSdkError::other("Failed to set content type"))?;
        opts.headers(&headers);

        opts.body(Some(&wasm_bindgen::JsValue::from_str(
            &serde_json::to_string(body)?,
        )));

        let request = web_sys::Request::new_with_str_and_init(&url, &opts)
            .map_err(|_| StorageSdkError::other("Failed to create request"))?;

        let window = web_sys::window().ok_or_else(|| StorageSdkError::other("No window"))?;
        let response_promise = window
            .fetch_with_request(&request)
            .map_err(|_| StorageSdkError::other("Fetch failed"))?;
        let response = wasm_bindgen_futures::JsFuture::from(response_promise)
            .await
            .map_err(|_| StorageSdkError::other("Fetch future failed"))?
            .dyn_into::<web_sys::Response>()
            .map_err(|_| StorageSdkError::other("Invalid response"))?;

        if !response.ok() {
            return Err(StorageSdkError::other(format!(
                "HTTP error: {}",
                response.status()
            )));
        }

        let json_promise = response
            .json()
            .map_err(|_| StorageSdkError::other("Failed to parse JSON"))?;
        let json_value = wasm_bindgen_futures::JsFuture::from(json_promise)
            .await
            .map_err(|_| StorageSdkError::other("JSON future failed"))?;

        let result: T = serde_wasm_bindgen::from_value(json_value)
            .map_err(|e| StorageSdkError::other(e.to_string()))?;

        Ok(result)
    }

    async fn http_get<T: serde::de::DeserializeOwned>(&self, path: &str) -> StorageSdkResult<T> {
        let response = self.http_without_body("GET", path).await?;
        let json_promise = response
            .json()
            .map_err(|_| StorageSdkError::other("Failed to parse JSON"))?;
        let json_value = wasm_bindgen_futures::JsFuture::from(json_promise)
            .await
            .map_err(|_| StorageSdkError::other("JSON future failed"))?;
        serde_wasm_bindgen::from_value(json_value)
            .map_err(|e| StorageSdkError::other(e.to_string()))
    }

    async fn http_without_body(
        &self,
        method: &str,
        path: &str,
    ) -> StorageSdkResult<web_sys::Response> {
        let url = format!("{}{}", self.base_url, path);
        let token = (self.token_provider)().await?;

        let mut opts = web_sys::RequestInit::new();
        opts.method(method);
        opts.mode(web_sys::RequestMode::Cors);

        let headers = web_sys::Headers::new()
            .map_err(|_| StorageSdkError::other("Failed to create headers"))?;
        headers
            .set("Authorization", &format!("Bearer {}", token))
            .map_err(|_| StorageSdkError::other("Failed to set auth header"))?;
        opts.headers(&headers);

        let request = web_sys::Request::new_with_str_and_init(&url, &opts)
            .map_err(|_| StorageSdkError::other("Failed to create request"))?;

        let window = web_sys::window().ok_or_else(|| StorageSdkError::other("No window"))?;
        let response_promise = window
            .fetch_with_request(&request)
            .map_err(|_| StorageSdkError::other("Fetch failed"))?;
        let response = wasm_bindgen_futures::JsFuture::from(response_promise)
            .await
            .map_err(|_| StorageSdkError::other("Fetch future failed"))?
            .dyn_into::<web_sys::Response>()
            .map_err(|_| StorageSdkError::other("Invalid response"))?;

        if !response.ok() {
            return Err(StorageSdkError::other(format!(
                "HTTP error: {}",
                response.status()
            )));
        }

        Ok(response)
    }

    /// Create a new SQL database.
    pub async fn create_sql_db(&self, name: &str) -> StorageSdkResult<SqlDatabaseHandle> {
        let request = serde_json::json!({ "name": name });
        let db_info: of_storage_api_client::models::DatabaseResource =
            self.http_post("/storage/databases", &request).await?;

        let database = self.open_local_database(&db_info.id).await?;

        Ok(SqlDatabaseHandle {
            sdk: self.clone(),
            info: DatabaseInfo {
                id: db_info.id,
                name: db_info.name.unwrap_or_default(),
                application_id: self.application_id.clone(),
            },
            database,
        })
    }

    /// Open an existing SQL database by ID.
    pub async fn open_sql_db(&self, id: DatabaseId) -> StorageSdkResult<SqlDatabaseHandle> {
        let db_info: of_storage_api_client::models::DatabaseDetailResponse =
            self.http_get(&format!("/storage/databases/{}", id)).await?;

        let database = self.open_local_database(&id).await?;

        Ok(SqlDatabaseHandle {
            sdk: self.clone(),
            info: DatabaseInfo {
                id: db_info.id,
                name: db_info.name.unwrap_or_default(),
                application_id: db_info.application_id,
            },
            database,
        })
    }

    /// List all SQL databases.
    pub async fn list_sql_dbs(&self) -> StorageSdkResult<Vec<DatabaseInfo>> {
        let databases: Vec<of_storage_api_client::models::DatabaseResource> =
            self.http_get("/storage/databases").await?;

        Ok(databases
            .into_iter()
            .map(|d| DatabaseInfo {
                id: d.id,
                name: d.name.unwrap_or_default(),
                application_id: self.application_id.clone(),
            })
            .collect())
    }

    /// Create a KV resource and open its local store.
    pub async fn create_kv_store(&self, name: &str) -> StorageSdkResult<KvStoreHandle> {
        let request = CreateResourceRequest {
            name: Some(name.into()),
        };
        let resource: DatabaseResource = self.http_post("/storage/kv/create", &request).await?;
        self.kv_handle(kv_info(resource, self.application_id.clone()))
            .await
    }

    /// Get KV resource details and open its local store.
    pub async fn open_kv_store(&self, id: KvStoreId) -> StorageSdkResult<KvStoreHandle> {
        let detail: DatabaseDetailResponse = self.http_get(&format!("/storage/kv/{id}")).await?;
        self.kv_handle(kv_info(
            DatabaseResource {
                id: detail.id,
                name: detail.name,
            },
            detail.application_id,
        ))
        .await
    }

    /// List KV resources in the current namespace.
    pub async fn list_kv_stores(&self) -> StorageSdkResult<Vec<KvStoreInfo>> {
        let resources: Vec<DatabaseResource> = self.http_get("/storage/kv").await?;
        Ok(resources
            .into_iter()
            .map(|resource| kv_info(resource, self.application_id.clone()))
            .collect())
    }

    /// Delete a KV resource from the remote catalog.
    pub async fn delete_kv_store(&self, id: KvStoreId) -> StorageSdkResult<()> {
        self.http_without_body("DELETE", &format!("/storage/kv/{id}"))
            .await?;
        Ok(())
    }

    async fn kv_handle(&self, info: KvStoreInfo) -> StorageSdkResult<KvStoreHandle> {
        let kv_store = self.open_local_kv_store(&info.id).await?;
        Ok(KvStoreHandle { info, kv_store })
    }

    /// Create a new filesystem.
    pub async fn create_filesystem(&self, name: &str) -> StorageSdkResult<FilesystemHandle> {
        let request = serde_json::json!({ "name": name });
        let info: of_storage_api_client::models::FileSystemResourceResponse =
            self.http_post("/storage/filesystems", &request).await?;

        let fs = self.open_local_filesystem(&info.id).await?;

        Ok(FilesystemHandle {
            sdk: self.clone(),
            info: FilesystemInfo {
                id: info.id,
                name: info.name.unwrap_or_default(),
                application_id: self.application_id.clone(),
            },
            filesystem: fs,
        })
    }

    /// Open an existing filesystem by ID.
    pub async fn open_filesystem(&self, id: FilesystemId) -> StorageSdkResult<FilesystemHandle> {
        let info: of_storage_api_client::models::FileSystemDetailResponse = self
            .http_get(&format!("/storage/filesystems/{}", id))
            .await?;

        let fs = self.open_local_filesystem(&id).await?;

        Ok(FilesystemHandle {
            sdk: self.clone(),
            info: FilesystemInfo {
                id: info.id,
                name: info.name.unwrap_or_default(),
                application_id: info.application_id,
            },
            filesystem: fs,
        })
    }

    /// List all filesystems.
    pub async fn list_filesystems(&self) -> StorageSdkResult<Vec<FilesystemInfo>> {
        let filesystems: Vec<of_storage_api_client::models::FileSystemResourceResponse> =
            self.http_get("/storage/filesystems").await?;

        Ok(filesystems
            .into_iter()
            .map(|f| FilesystemInfo {
                id: f.id,
                name: f.name.unwrap_or_default(),
                application_id: self.application_id.clone(),
            })
            .collect())
    }

    async fn open_local_database(&self, id: &DatabaseId) -> StorageSdkResult<SqlDatabase> {
        let db_name = format!("ofdb-{}", id);
        let database = SqlDatabase::open_indexeddb(&db_name)
            .await
            .map_err(|e| StorageSdkError::database(e.to_string()))?;

        Ok(database)
    }

    async fn open_local_kv_store(&self, id: &KvStoreId) -> StorageSdkResult<ofdb_kv::Client> {
        let db_name = format!("ofkv-{}", id);
        let database = ofdb_kv::Database::open_indexeddb(&db_name)
            .await
            .map_err(|e| StorageSdkError::kv_store(e.to_string()))?;

        Ok(database.client())
    }

    async fn open_local_filesystem(
        &self,
        id: &FilesystemId,
    ) -> StorageSdkResult<file_system::FileSystem> {
        let fs_name = format!("offs-{}", id);
        let fs = file_system::FileSystem::open(&fs_name)
            .await
            .map_err(|e| StorageSdkError::filesystem(e.to_string()))?;

        Ok(fs)
    }

    fn create_store_identity(&self, resource_id: ResourceId) -> StoreIdentity {
        let store_id = Uuid::from_u128(resource_id.0.as_u128());
        let replica_id = Uuid::from_u128(self.device_id.0.as_u128());
        let mut schema_fingerprint = [0u8; 32];
        schema_fingerprint[..16].copy_from_slice(&resource_id.0.as_u128().to_le_bytes());
        schema_fingerprint[16..].copy_from_slice(&self.device_id.0.as_u128().to_le_bytes());

        StoreIdentity {
            store_id,
            replica_id,
            creation_epoch: 1,
            schema_fingerprint,
        }
    }
}

/// Handle for a SQL database with built-in sync transport (browser/WASM).
#[cfg(feature = "browser")]
pub struct SqlDatabaseHandle {
    sdk: StorageSdk,
    info: DatabaseInfo,
    database: SqlDatabase,
}

#[cfg(feature = "browser")]
impl SqlDatabaseHandle {
    pub fn id(&self) -> DatabaseId {
        self.info.id
    }

    pub fn name(&self) -> &str {
        &self.info.name
    }

    pub fn application_id(&self) -> &str {
        &self.info.application_id
    }

    /// Get the underlying database (for direct SQL execution).
    pub fn database(&self) -> &SqlDatabase {
        &self.database
    }

    /// Execute SQL directly on the local database.
    pub async fn execute(&self, sql: &str) -> StorageSdkResult<Vec<QueryResult>> {
        let client = self.database.client();
        let mut tx = client
            .transaction()
            .await
            .map_err(|e| StorageSdkError::database(e.to_string()))?;
        let result = tx
            .execute_sql(sql, None::<&QueryParams>)
            .await
            .map_err(|e| StorageSdkError::database(e.to_string()))?;
        tx.commit()
            .await
            .map_err(|e| StorageSdkError::database(e.to_string()))?;
        Ok(result)
    }

    /// Synchronize with another device using the built-in transport.
    pub async fn synchronize(
        &self,
        _direction: ClientSyncDirection,
        role: SyncRole,
    ) -> StorageSdkResult<OfdbSyncResult> {
        let sync_url = format!("{}/sync/ws", self.sdk.base_url);
        let token = (self.sdk.token_provider)().await?;

        let mut transport = BrowserSyncTransport::connect(&sync_url, &token)
            .await
            .map_err(|e| StorageSdkError::Sync(e.into()))?;

        let mut config = SessionConfig::default();
        config.direction = ofdb_sql::SyncDirection::Bidirectional;

        let result = self
            .database
            .synchronize_checked(&mut transport, &config, role, || async { Ok(()) })
            .await
            .map_err(|e| StorageSdkError::database(e.to_string()))?;

        Ok(result)
    }
}

/// Handle for the local store of a KV resource (browser/WASM).
#[cfg(feature = "browser")]
pub struct KvStoreHandle {
    info: KvStoreInfo,
    kv_store: ofdb_kv::Client,
}

#[cfg(feature = "browser")]
impl KvStoreHandle {
    pub fn id(&self) -> KvStoreId {
        self.info.id
    }

    pub fn name(&self) -> &str {
        &self.info.name
    }

    pub fn application_id(&self) -> &str {
        &self.info.application_id
    }

    pub fn kv_store(&self) -> &ofdb_kv::Client {
        &self.kv_store
    }

    pub async fn get(&self, key: &[u8]) -> StorageSdkResult<Option<Vec<u8>>> {
        let key_str = String::from_utf8(key.to_vec())
            .map_err(|e| StorageSdkError::kv_store(e.to_string()))?;
        let result = self
            .kv_store
            .get(&key_str)
            .await
            .map_err(|e| StorageSdkError::kv_store(e.to_string()))?;
        Ok(result.map(value_to_bytes))
    }

    pub async fn set(&self, key: &[u8], value: &[u8]) -> StorageSdkResult<()> {
        let key_str = String::from_utf8(key.to_vec())
            .map_err(|e| StorageSdkError::kv_store(e.to_string()))?;
        let value_str = String::from_utf8(value.to_vec())
            .map_err(|e| StorageSdkError::kv_store(e.to_string()))?;
        let value = bytes_to_value(value_str.as_bytes());
        self.kv_store
            .set(&key_str, value, None::<i64>)
            .await
            .map_err(|e| StorageSdkError::kv_store(e.to_string()))
    }

    pub async fn delete(&self, key: &[u8]) -> StorageSdkResult<()> {
        let key_str = String::from_utf8(key.to_vec())
            .map_err(|e| StorageSdkError::kv_store(e.to_string()))?;
        self.kv_store
            .delete(&key_str)
            .await
            .map_err(|e| StorageSdkError::kv_store(e.to_string()))
    }
}

/// Handle for a filesystem with built-in sync transport (browser/WASM).
#[cfg(feature = "browser")]
pub struct FilesystemHandle {
    sdk: StorageSdk,
    info: FilesystemInfo,
    filesystem: file_system::FileSystem,
}

#[cfg(feature = "browser")]
impl FilesystemHandle {
    pub fn id(&self) -> FilesystemId {
        self.info.id
    }

    pub fn name(&self) -> &str {
        &self.info.name
    }

    pub fn application_id(&self) -> &str {
        &self.info.application_id
    }

    pub fn filesystem(&self) -> &file_system::FileSystem {
        &self.filesystem
    }
}

/// Convert ofdb_value::Value to bytes.
#[cfg(feature = "browser")]
fn value_to_bytes(value: OfdbValue) -> Vec<u8> {
    match value {
        OfdbValue::Blob(bytes) => bytes,
        OfdbValue::Text(s) => s.into_bytes(),
        OfdbValue::Integer(i) => i.to_string().into_bytes(),
        OfdbValue::Float(f) => f.to_string().into_bytes(),
        OfdbValue::Bool(b) => b.to_string().into_bytes(),
        OfdbValue::Uuid(u) => u.to_string().into_bytes(),
        OfdbValue::Null => Vec::new(),
        OfdbValue::Json(j) => serde_json::to_vec(&j).unwrap_or_default(),
        OfdbValue::Type(_) => Vec::new(),
    }
}

/// Convert bytes to ofdb_value::Value.
#[cfg(feature = "browser")]
fn bytes_to_value(bytes: &[u8]) -> OfdbValue {
    if let Ok(s) = String::from_utf8(bytes.to_vec()) {
        OfdbValue::Text(s)
    } else {
        OfdbValue::Blob(bytes.to_vec())
    }
}
