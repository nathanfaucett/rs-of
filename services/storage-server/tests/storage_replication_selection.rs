#![cfg(feature = "network")]
#![allow(
    clippy::absolute_paths,
    reason = "Test code uses std and external crates directly"
)]

use std::{
    collections::HashMap,
    env, fs,
    net::SocketAddr,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Path as AxumPath, State},
    http::{Request, StatusCode},
    routing::{get, post},
};
use db::adapters::EmbeddedDatabase;
use file_system::{FileHandleId, FileOperation, FileResponse, FileServiceError, OpenRequest};
use futures::{SinkExt, StreamExt};
use iroh::{
    Endpoint, EndpointId, SecretKey,
    address_lookup::MemoryLookup,
    endpoint::{RecvStream, SendStream, presets},
};
use iroh_chain::{DATA_ALPN, EndpointIdStore, Server};
use management_service::{
    ManagementService,
    ofdb::{DbPermissionRepo, DbRoleRepo, provision_initial_operator, up},
};
use of_model::storage::{
    contract::{
        request::StorageRequest,
        response::{StorageErrorCode, StorageResponse},
    },
    namespace::StorageNamespace,
};
use of_model::{
    contract::{
        authorization_details::{
            AuthorizationDetail, StorageAuthorizationAction, StorageAuthorizationDetail,
        },
        principal_type::PrincipalType,
        standard_claims::StandardClaims,
        token_type::TokenType,
        token_use::TokenUse,
    },
    device::contract::{
        approved_device_endpoints::ApprovedDeviceEndpoints,
        device_endpoint_identity::DeviceEndpointIdentity,
    },
    id::Id,
    idp::contract::{
        introspection_response::IntrospectionResponse,
        permission_evaluation::MANAGEMENT_APPLICATION_URI,
    },
};
use ofdb_kv::Value as KvValue;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use storage_server::{
    DeviceClient, IdpClient, RouterState, StorageRuntime, build_shared_http_runtime_with_server,
};
use storage_service::{
    database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio::{
    net::TcpListener,
    sync::RwLock,
    time::{sleep, timeout},
};
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

const DATABASE_STREAM_KIND: u8 = 1;
const FILESYSTEM_STREAM_KIND: u8 = 2;
const FILESYSTEM_PROTOCOL_VERSION: u8 = 5;

#[derive(Deserialize, Serialize)]
enum FileSystemFrame {
    Hello {
        version: u8,
        resource: FileSystemResource,
        deleted: bool,
    },
    Metadata(Vec<u8>),
    Request {
        id: u64,
        operation: FileOperation,
    },
    Response {
        id: u64,
        response: FileResponse<EndpointId>,
    },
    MetadataWake,
    Catalog(file_system::CatalogEntry),
}

#[derive(Deserialize, Serialize)]
struct FileSystemResource {
    owner_subject: String,
    application_id: String,
    filesystem_id: String,
}

#[derive(Clone)]
struct KvNamespace {
    user: String,
    application: Id,
}

impl StorageNamespace for KvNamespace {
    fn user_sub(&self) -> &str {
        &self.user
    }

    fn application_id(&self) -> Id {
        self.application
    }
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "commit consumes the KV transaction"
)]
async fn seed_kv(runtime: &DatabaseRuntime, scope: &KvNamespace, marker: &str) -> Id {
    let (resource, database) = runtime
        .create_kv(scope, Some(marker.to_owned()))
        .expect("create KV Resource");
    let mut transaction = database
        .client()
        .transaction()
        .await
        .expect("open KV transaction");
    transaction
        .set("replica-proof", KvValue::Text(marker.to_owned()), None)
        .await
        .expect("write KV proof");
    transaction.commit().await.expect("commit KV proof");
    resource.id
}

#[derive(Clone, Default)]
struct DeviceDirectory {
    identities: Arc<RwLock<HashMap<Id, DeviceEndpointIdentity>>>,
    list_requests: Arc<AtomicUsize>,
    endpoint_lookups: Arc<AtomicUsize>,
    missing_endpoint_lookups: Arc<AtomicUsize>,
}

async fn issue_device_token() -> Json<Value> {
    Json(json!({
        "access_token": "storage-device-token",
        "token_type": "Bearer",
        "expires_in": 300,
        "scope": "management.device.list management.device.lookup",
        "iss": "https://idp.example"
    }))
}

async fn list_approved_device_endpoints(
    State(directory): State<DeviceDirectory>,
) -> Json<ApprovedDeviceEndpoints> {
    directory.list_requests.fetch_add(1, Ordering::Relaxed);
    let endpoint_ids = directory
        .identities
        .read()
        .await
        .values()
        .map(|identity| identity.endpoint_id.clone())
        .collect();
    Json(ApprovedDeviceEndpoints { endpoint_ids })
}

async fn lookup_device_identity(
    State(directory): State<DeviceDirectory>,
    AxumPath(device_id): AxumPath<Id>,
) -> Result<Json<DeviceEndpointIdentity>, StatusCode> {
    directory
        .identities
        .read()
        .await
        .get(&device_id)
        .cloned()
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

async fn lookup_device_endpoint(
    State(directory): State<DeviceDirectory>,
    AxumPath(endpoint_id): AxumPath<String>,
) -> Result<Json<DeviceEndpointIdentity>, StatusCode> {
    directory.endpoint_lookups.fetch_add(1, Ordering::Relaxed);
    let identity = directory
        .identities
        .read()
        .await
        .values()
        .find(|identity| identity.endpoint_id == endpoint_id)
        .cloned();
    if let Some(identity) = identity {
        Ok(Json(identity))
    } else {
        directory
            .missing_endpoint_lookups
            .fetch_add(1, Ordering::Relaxed);
        Err(StatusCode::NOT_FOUND)
    }
}

fn introspection(
    subject: Id,
    application_id: Id,
    audience: &str,
    storage_access: bool,
) -> IntrospectionResponse {
    IntrospectionResponse {
        claims: StandardClaims {
            r#type: TokenType::Bearer,
            r#use: TokenUse::Access,
            exp: i64::MAX,
            iat: 1,
            nbf: 1,
            iss: "https://idp.example".into(),
            aud: audience.into(),
            client_id: "test-client".into(),
            sub: subject.to_string(),
            principal_type: PrincipalType::User,
            resource: storage_access.then(|| audience.to_owned()),
            authorization_details: storage_access.then(|| {
                vec![AuthorizationDetail::Storage(StorageAuthorizationDetail {
                    actions: vec![
                        StorageAuthorizationAction::Read,
                        StorageAuthorizationAction::Write,
                    ],
                })]
            }),
            scope: Vec::new(),
        },
        application_id: application_id.to_string(),
    }
}

fn test_idp_client(
    manager: Id,
    management_application: Id,
    user_one: Id,
    user_two: Id,
    application: Id,
) -> IdpClient {
    let identities = HashMap::from([
        (
            "management".to_owned(),
            introspection(
                manager,
                management_application,
                MANAGEMENT_APPLICATION_URI,
                false,
            ),
        ),
        (
            "user-one".to_owned(),
            introspection(user_one, application, "storage:databases", true),
        ),
        (
            "user-two".to_owned(),
            introspection(user_two, application, "storage:databases", true),
        ),
        (
            "filesystem-user-one".to_owned(),
            introspection(user_one, application, "storage:filesystems", true),
        ),
        (
            "filesystem-user-two".to_owned(),
            introspection(user_two, application, "storage:filesystems", true),
        ),
    ]);
    IdpClient::local(move |token| {
        let identity = identities
            .get(&token)
            .cloned()
            .ok_or(storage_server::IdpIntrospectionError::InvalidToken);
        async move { identity }
    })
}

async fn build_storage_runtime(
    root: &Path,
    mock_base: &str,
    server: Server,
    manager: Id,
    management_application: Id,
    user_one: Id,
    user_two: Id,
    application: Id,
) -> (EmbeddedDatabase, StorageRuntime) {
    let database = EmbeddedDatabase::open(root.join("control"))
        .await
        .expect("open owner database");
    let runtime = build_storage_runtime_with_database(
        root,
        mock_base,
        server,
        &database,
        manager,
        management_application,
        user_one,
        user_two,
        application,
        true,
    )
    .await;
    (database, runtime)
}

async fn build_storage_runtime_with_database(
    root: &Path,
    mock_base: &str,
    server: Server,
    database: &EmbeddedDatabase,
    manager: Id,
    management_application: Id,
    user_one: Id,
    user_two: Id,
    application: Id,
    start_replication: bool,
) -> StorageRuntime {
    let replica_root = root.join("replicas");
    fs::create_dir_all(&replica_root).expect("create Device Replica root");
    let client = database.client();
    up(&client).await.expect("Management schema");
    provision_initial_operator(&client, manager, management_application)
        .await
        .expect("Management administrator policy");

    let endpoint_id = server.endpoint().id().to_string();
    let device_client = DeviceClient::new(
        &format!("{mock_base}/device"),
        &format!("{mock_base}/idp"),
        "storage-service",
        "test-secret",
        "https://idp.example",
        MANAGEMENT_APPLICATION_URI,
    )
    .expect("Storage Device client");
    let state = RouterState::new(format!("{mock_base}/storage"), endpoint_id)
        .with_idp_client(test_idp_client(
            manager,
            management_application,
            user_one,
            user_two,
            application,
        ))
        .with_device_client(device_client)
        .with_management_policy(
            ManagementService::new(
                DbPermissionRepo::new(client.clone()),
                DbRoleRepo::new(client),
            ),
            management_application,
        );
    let mut runtime = build_shared_http_runtime_with_server(
        state,
        root,
        &replica_root,
        "/storage",
        database,
        server,
        CancellationToken::new(),
    )
    .expect("build active Storage runtime");
    runtime.set_policy_changes(
        database
            .database
            .sync_changes()
            .expect("subscribe to current Management policy"),
    );
    if start_replication {
        runtime
            .start_background_tasks()
            .expect("start Storage replication");
    }
    runtime
}

async fn bind_endpoint(lookup: &MemoryLookup) -> Endpoint {
    bind_endpoint_with_key(lookup, SecretKey::generate()).await
}

async fn bind_endpoint_with_key(lookup: &MemoryLookup, secret_key: SecretKey) -> Endpoint {
    Endpoint::builder(presets::Minimal)
        .secret_key(secret_key)
        .alpns(vec![DATA_ALPN.to_vec()])
        .address_lookup(lookup.clone())
        .bind()
        .await
        .expect("bind Device endpoint")
}

async fn request(
    router: &Router,
    method: &str,
    uri: &str,
    token: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"));
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
    let response = router
        .clone()
        .oneshot(builder.body(body).expect("Storage API request"))
        .await
        .expect("Storage API response");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("Storage API response body");
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("Storage API JSON response")
    };
    (status, body)
}

async fn ensure_database(router: &Router, token: &str, creation_key: &str) -> String {
    let (status, body) = request(
        router,
        "PUT",
        "/storage/databases/ensure",
        token,
        Some(json!({ "creationKey": creation_key, "name": creation_key })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ensure SQL Resource: {body}");
    body["id"].as_str().expect("SQL Resource ID").to_owned()
}

async fn select_resource(
    router: &Router,
    device_id: Id,
    user_id: Id,
    application_id: Id,
    resource_id: &str,
) {
    let (status, body) = request(
        router,
        "PUT",
        "/storage/selections",
        "management",
        Some(json!({
            "deviceId": device_id,
            "userId": user_id,
            "applicationId": application_id,
            "resourceKind": "sql",
            "resourceId": resource_id,
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "select SQL Resource: {body}"
    );
}

async fn deselect_resource(
    router: &Router,
    device_id: Id,
    user_id: Id,
    application_id: Id,
    resource_id: &str,
) {
    let (status, body) = request(
        router,
        "DELETE",
        &format!("/storage/selections/{device_id}/{user_id}/{application_id}/sql/{resource_id}"),
        "management",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "deselect SQL Resource: {body}"
    );
}

async fn select_kv_resource(
    router: &Router,
    device_id: Id,
    user_id: Id,
    application_id: Id,
    resource_id: &str,
) {
    let (status, body) = request(
        router,
        "PUT",
        "/storage/selections",
        "management",
        Some(json!({
            "deviceId": device_id,
            "userId": user_id,
            "applicationId": application_id,
            "resourceKind": "kv",
            "resourceId": resource_id,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "select KV Resource: {body}");
}

async fn deselect_kv_resource(
    router: &Router,
    device_id: Id,
    user_id: Id,
    application_id: Id,
    resource_id: &str,
) {
    let (status, body) = request(
        router,
        "DELETE",
        &format!("/storage/selections/{device_id}/{user_id}/{application_id}/kv/{resource_id}"),
        "management",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "deselect KV Resource: {body}"
    );
}

async fn select_file_system_resource(
    router: &Router,
    context: &str,
    device_id: Id,
    user_id: Id,
    application_id: Id,
    resource_id: &str,
) {
    let (status, body) = request(
        router,
        "PUT",
        "/storage/selections",
        "management",
        Some(json!({
            "deviceId": device_id,
            "userId": user_id,
            "applicationId": application_id,
            "resourceKind": "filesystem",
            "resourceId": resource_id,
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "select filesystem {resource_id} in {context} for Device {device_id}, User {user_id}, Application {application_id}: {body}"
    );
}

async fn deselect_file_system_resource(
    router: &Router,
    device_id: Id,
    user_id: Id,
    application_id: Id,
    resource_id: &str,
) {
    let (status, body) = request(
        router,
        "DELETE",
        &format!(
            "/storage/selections/{device_id}/{user_id}/{application_id}/filesystem/{resource_id}"
        ),
        "management",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "deselect filesystem: {body}"
    );
}

async fn create_file_system_resource(router: &Router, token: &str, name: &str) -> String {
    let (status, body) = request(
        router,
        "POST",
        "/storage/filesystems",
        token,
        Some(json!({ "name": name })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "create filesystem Resource: {body}"
    );
    body["id"]
        .as_str()
        .expect("filesystem Resource ID")
        .to_owned()
}

async fn register_file_system_replica(
    database: &EmbeddedDatabase,
    replica_root: &Path,
    local_peer: iroh::EndpointId,
    namespace: &KvNamespace,
    resource_id: &str,
) {
    let runtime =
        ScopedFileSystemRuntime::with_shared(database.storage.clone(), replica_root, local_peer)
            .expect("open target filesystem catalog");
    let resource_id = file_system::FileSystemId::parse(resource_id).expect("filesystem ID");
    runtime
        .register_selected_resource(namespace, resource_id)
        .await
        .expect("register target filesystem placeholder");
}

async fn serve_storage_router(router: Router) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Storage HTTP listener");
    let address = listener.local_addr().expect("Storage HTTP address");
    let task = tokio::spawn(async move {
        axum::serve(listener, router)
            .await
            .expect("serve Storage HTTP API");
    });
    (address, task)
}

async fn storage_socket_request(
    address: SocketAddr,
    token: &str,
    resource_id: &str,
    request: StorageRequest,
) -> StorageResponse {
    try_storage_socket_request(address, token, resource_id, request)
        .await
        .expect("public Storage filesystem socket is authorized")
}

async fn try_storage_socket_request(
    address: SocketAddr,
    token: &str,
    resource_id: &str,
    request: StorageRequest,
) -> Option<StorageResponse> {
    let url = format!("ws://{address}/storage?access_token={token}&filesystem_id={resource_id}");
    let (mut socket, _) = match connect_async(url).await {
        Ok(connection) => connection,
        Err(tokio_tungstenite::tungstenite::Error::Http(response))
            if response.status() == StatusCode::UNAUTHORIZED =>
        {
            return None;
        }
        Err(error) => panic!("connect to public Storage filesystem socket: {error}"),
    };
    let request = serde_json::to_string(&request).expect("serialize Storage request");
    socket
        .send(Message::Text(request.into()))
        .await
        .expect("send Storage request");
    let response = timeout(Duration::from_secs(5), socket.next())
        .await
        .expect("Storage socket response timeout")
        .expect("Storage socket closed before response")
        .expect("read Storage socket response");
    let Message::Text(response) = response else {
        panic!("Storage socket returned a non-text response");
    };
    let response = serde_json::from_str(response.as_str()).expect("decode Storage response");
    socket.close(None).await.expect("close Storage socket");
    timeout(Duration::from_secs(5), async {
        while let Some(Ok(_)) = socket.next().await {}
    })
    .await
    .expect("Storage releases the closed websocket");
    Some(response)
}

async fn execute_sql(
    router: &Router,
    token: &str,
    resource_id: &str,
    sql: &str,
) -> (StatusCode, Value) {
    request(
        router,
        "POST",
        &format!("/storage/databases/{resource_id}/sql"),
        token,
        Some(json!({
            "statements": [{ "sql": sql, "params": [] }]
        })),
    )
    .await
}

fn result_contains(body: &Value, expected: &str) -> bool {
    body["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|result| result["rows"].as_array())
        .flatten()
        .filter_map(|row| row.as_array())
        .flatten()
        .any(|cell| cell["value"] == expected)
}

async fn wait_for_sql_value(router: &Router, token: &str, resource_id: &str, expected: &str) {
    timeout(Duration::from_secs(30), async {
        loop {
            let (status, body) = execute_sql(
                router,
                token,
                resource_id,
                "SELECT value FROM owner_boundary_proof",
            )
            .await;
            if status == StatusCode::OK && result_contains(&body, expected) {
                return;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("selected SQL history reaches the other Storage runtime");
}

async fn wait_for_sql_values(
    router: &Router,
    token: &str,
    resource_id: &str,
    query: &str,
    expected: &[&str],
) {
    timeout(Duration::from_secs(30), async {
        loop {
            let (status, body) = execute_sql(router, token, resource_id, query).await;
            if status == StatusCode::OK
                && expected.iter().all(|value| result_contains(&body, value))
            {
                return;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("selected SQL history converges across Storage runtimes");
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "the acceptance covers the composed public Storage runtime seam"
)]
fn storage_runtime_replicates_selected_sql_for_multiple_users_and_rejects_forged_claims() {
    // Coverage instrumentation inflates this composed runtime future beyond the default test stack.
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_stack_size(64 * 1024 * 1024)
        .enable_all()
        .build()
        .expect("test runtime")
        .block_on(async {
        let root = env::temp_dir().join(format!("storage-replication-selection-{}", Id::now_v7()));
        fs::create_dir_all(&root).expect("create test root");
        let manager = Id::now_v7();
        let management_application = Id::now_v7();
        let user_one = Id::now_v7();
        let user_two = Id::now_v7();
        let application = Id::now_v7();
        let device_one = Id::now_v7();
        let device_two = Id::now_v7();
        let unselected_device = Id::now_v7();

        let lookup = MemoryLookup::new();
        let endpoint_one_key = SecretKey::generate();
        let endpoint_two_key = SecretKey::generate();
        let endpoint_one = bind_endpoint_with_key(&lookup, endpoint_one_key.clone()).await;
        let endpoint_two = bind_endpoint_with_key(&lookup, endpoint_two_key.clone()).await;
        let unselected_endpoint = bind_endpoint(&lookup).await;
        for endpoint in [&endpoint_one, &endpoint_two, &unselected_endpoint] {
            lookup.set_endpoint_info(endpoint.addr());
        }
        let server_one = Server::new(endpoint_one.clone(), EndpointIdStore::default());
        let server_two = Server::new(endpoint_two.clone(), EndpointIdStore::default());
        let server_two_id = endpoint_two.id();

        let directory = DeviceDirectory::default();
        for (device_id, endpoint) in [
            (device_one, &endpoint_one),
            (device_two, &endpoint_two),
            (unselected_device, &unselected_endpoint),
        ] {
            directory.identities.write().await.insert(
                device_id,
                DeviceEndpointIdentity {
                    device_id,
                    endpoint_id: endpoint.id().to_string(),
                    admin_allowed: true,
                },
            );
        }
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("Device mock listener");
        let mock_base = format!("http://{}", listener.local_addr().expect("mock address"));
        let mock_router = Router::new()
            .route("/idp/oauth2/token", post(issue_device_token))
            .route(
                "/device/devices/endpoints",
                get(list_approved_device_endpoints),
            )
            .route(
                "/device/devices/endpoints/{endpoint_id}",
                get(lookup_device_endpoint),
            )
            .route(
                "/device/devices/identities/{device_id}",
                get(lookup_device_identity),
            )
            .with_state(directory.clone());
        let mock_server = tokio::spawn(async move {
            axum::serve(listener, mock_router)
                .await
                .expect("serve Device API fixture");
        });

        let (database_one, runtime_one) = build_storage_runtime(
            &root.join("device-one"),
            &mock_base,
            server_one,
            manager,
            management_application,
            user_one,
            user_two,
            application,
        )
        .await;
        let (database_two, runtime_two) = build_storage_runtime(
            &root.join("device-two"),
            &mock_base,
            server_two,
            manager,
            management_application,
            user_one,
            user_two,
            application,
        )
        .await;
        let router_one = runtime_one.router();
        let router_two = runtime_two.router();

        let user_one_resource = ensure_database(&router_one, "user-one", "user-one-vault").await;
        let user_two_resource = ensure_database(&router_one, "user-two", "user-two-vault").await;
        assert_ne!(user_one_resource, user_two_resource);
        assert_eq!(
            ensure_database(&router_two, "user-one", "user-one-vault").await,
            user_one_resource,
            "creation keys resolve the same exact SQL Resource on both Devices"
        );
        assert_eq!(
            ensure_database(&router_two, "user-two", "user-two-vault").await,
            user_two_resource,
            "the second User keeps a separate SQL Resource identity"
        );

        for router in [&router_one, &router_two] {
            for device_id in [device_one, device_two] {
                select_resource(router, device_id, user_one, application, &user_one_resource).await;
                select_resource(router, device_id, user_two, application, &user_two_resource).await;
            }
        }

        for (token, resource_id, value) in [
            ("user-one", &user_one_resource, "user-one-replica"),
            ("user-two", &user_two_resource, "user-two-replica"),
        ] {
            let (status, body) = execute_sql(
                &router_one,
                token,
                resource_id,
                "CREATE TABLE owner_boundary_proof (id TEXT PRIMARY KEY, value TEXT)",
            )
            .await;
            assert_eq!(status, StatusCode::OK, "create proof table: {body}");
            let sql =
                format!("INSERT INTO owner_boundary_proof (id, value) VALUES ('proof', '{value}')");
            let (status, body) = execute_sql(&router_one, token, resource_id, &sql).await;
            assert_eq!(status, StatusCode::OK, "write User-owned SQL row: {body}");
        }
        let (status, body) = execute_sql(
            &router_one,
            "user-one",
            &user_one_resource,
            "CREATE TABLE offline_convergence_proof (id TEXT PRIMARY KEY, left_edit TEXT, right_edit TEXT)",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "create offline proof table: {body}");
        let (status, body) = execute_sql(
            &router_one,
            "user-one",
            &user_one_resource,
            "INSERT INTO offline_convergence_proof (id, left_edit, right_edit) VALUES ('shared', 'baseline', 'baseline')",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "write shared SQL baseline: {body}");

        timeout(Duration::from_secs(10), async {
            while directory.list_requests.load(Ordering::Relaxed) < 2 {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("both Storage runtimes load the approved Device inventory");
        sleep(Duration::from_millis(100)).await;

        wait_for_sql_value(
            &router_two,
            "user-one",
            &user_one_resource,
            "user-one-replica",
        )
        .await;
        wait_for_sql_value(
            &router_two,
            "user-two",
            &user_two_resource,
            "user-two-replica",
        )
        .await;
        wait_for_sql_values(
            &router_two,
            "user-one",
            &user_one_resource,
            "SELECT left_edit, right_edit FROM offline_convergence_proof",
            &["baseline"],
        )
        .await;

        runtime_one
            .shutdown()
            .await
            .expect("stop first Storage runtime before offline edits");
        runtime_two
            .shutdown()
            .await
            .expect("stop second Storage runtime before offline edits");
        let (status, body) = execute_sql(
            &router_one,
            "user-one",
            &user_one_resource,
            "UPDATE offline_convergence_proof SET left_edit = 'device-one-offline' WHERE id = 'shared'",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "first offline edit commits: {body}");
        let (status, body) = execute_sql(
            &router_two,
            "user-one",
            &user_one_resource,
            "UPDATE offline_convergence_proof SET right_edit = 'device-two-offline' WHERE id = 'shared'",
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "second offline edit commits: {body}"
        );
        drop(router_one);
        drop(router_two);
        endpoint_one.close().await;
        endpoint_two.close().await;

        drop(database_one);
        drop(database_two);
        let database_one = EmbeddedDatabase::open(root.join("device-one/control"))
            .await.expect("reopen source control");
        let database_two = EmbeddedDatabase::open(root.join("device-two/control"))
            .await.expect("reopen target control");
        let endpoint_one = bind_endpoint_with_key(&lookup, endpoint_one_key).await;
        let endpoint_two = bind_endpoint_with_key(&lookup, endpoint_two_key).await;
        lookup.set_endpoint_info(endpoint_one.addr());
        lookup.set_endpoint_info(endpoint_two.addr());
        let runtime_one = build_storage_runtime_with_database(
            &root.join("device-one"),
            &mock_base,
            Server::new(endpoint_one.clone(), EndpointIdStore::default()),
            &database_one,
            manager,
            management_application,
            user_one,
            user_two,
            application,
            true,
        )
        .await;
        let runtime_two = build_storage_runtime_with_database(
            &root.join("device-two"),
            &mock_base,
            Server::new(endpoint_two.clone(), EndpointIdStore::default()),
            &database_two,
            manager,
            management_application,
            user_one,
            user_two,
            application,
            true,
        )
        .await;
        let router_one = runtime_one.router();
        let router_two = runtime_two.router();
        wait_for_sql_values(
            &router_one,
            "user-one",
            &user_one_resource,
            "SELECT left_edit, right_edit FROM offline_convergence_proof",
            &["device-one-offline", "device-two-offline"],
        )
        .await;
        wait_for_sql_values(
            &router_two,
            "user-one",
            &user_one_resource,
            "SELECT left_edit, right_edit FROM offline_convergence_proof",
            &["device-one-offline", "device-two-offline"],
        )
        .await;
        let selection_uri = format!(
            "/storage/selections?deviceId={device_two}&userId={user_one}&applicationId={application}"
        );
        let (status, selection) = request(&router_two, "GET", &selection_uri, "management", None).await;
        assert_eq!(status, StatusCode::OK, "Selection survives restart");
        assert_eq!(selection["items"].as_array().map(Vec::len), Some(1));
        let (status, _) = execute_sql(
            &router_two,
            "user-one",
            &user_two_resource,
            "SELECT value FROM owner_boundary_proof",
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "User namespaces stay isolated"
        );

        for router in [&router_one, &router_two] {
            deselect_resource(
                router,
                device_two,
                user_one,
                application,
                &user_one_resource,
            )
            .await;
        }
        let retired_status = timeout(Duration::from_secs(10), async {
            loop {
                let (status, _) = execute_sql(
                    &router_two,
                    "user-one",
                    &user_one_resource,
                    "SELECT value FROM owner_boundary_proof",
                )
                .await;
                if status != StatusCode::OK {
                    return status;
                }
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("deselection retires the exact Device-local SQL Replica");
        assert_eq!(
            retired_status,
            StatusCode::CONFLICT,
            "the unselected local copy is fenced but the Resource remains registered"
        );
        let (status, body) = execute_sql(
            &router_two,
            "user-two",
            &user_two_resource,
            "SELECT value FROM owner_boundary_proof",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "other User Replica remains: {body}");
        assert!(result_contains(&body, "user-two-replica"));
        let (status, body) = execute_sql(
            &router_one,
            "user-one",
            &user_one_resource,
            "SELECT value FROM owner_boundary_proof",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "the Resource remains: {body}");
        assert!(result_contains(&body, "user-one-replica"));

        let (status, body) = execute_sql(
            &router_one,
            "user-two",
            &user_two_resource,
            "CREATE TABLE revocation_proof (id TEXT PRIMARY KEY, value TEXT)",
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "create revocation proof table: {body}"
        );
        let (status, body) = execute_sql(
            &router_one,
            "user-two",
            &user_two_resource,
            "INSERT INTO revocation_proof (id, value) VALUES ('baseline', 'before-revocation')",
        )
        .await;
        assert_eq!(status, StatusCode::OK, "write revocation baseline: {body}");
        wait_for_sql_values(
            &router_two,
            "user-two",
            &user_two_resource,
            "SELECT value FROM revocation_proof",
            &["before-revocation"],
        )
        .await;

        let failed_endpoint_lookups = directory.missing_endpoint_lookups.load(Ordering::Relaxed);
        directory.identities.write().await.remove(&device_two);
        let (status, body) = execute_sql(
            &router_one,
            "user-two",
            &user_two_resource,
            "INSERT INTO revocation_proof (id, value) VALUES ('device-one-late', 'device-one-after-revocation')",
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "authorized local write remains available: {body}"
        );
        timeout(Duration::from_secs(10), async {
            while directory.missing_endpoint_lookups.load(Ordering::Relaxed) <= failed_endpoint_lookups
            {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("Storage learns that the peer Device is revoked");

        let failed_endpoint_lookups = directory.missing_endpoint_lookups.load(Ordering::Relaxed);
        let (status, body) = execute_sql(
            &router_two,
            "user-two",
            &user_two_resource,
            "INSERT INTO revocation_proof (id, value) VALUES ('device-two-late', 'device-two-after-revocation')",
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "revoked Device keeps its local Resource: {body}"
        );
        timeout(Duration::from_secs(10), async {
            while directory.missing_endpoint_lookups.load(Ordering::Relaxed) <= failed_endpoint_lookups
            {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the revoked runtime denies a new native relationship");

        let (status, device_one_rows) = execute_sql(
            &router_one,
            "user-two",
            &user_two_resource,
            "SELECT value FROM revocation_proof",
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(result_contains(
            &device_one_rows,
            "device-one-after-revocation"
        ));
        assert!(!result_contains(
            &device_one_rows,
            "device-two-after-revocation"
        ));
        let (status, device_two_rows) = execute_sql(
            &router_two,
            "user-two",
            &user_two_resource,
            "SELECT value FROM revocation_proof",
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(result_contains(
            &device_two_rows,
            "device-two-after-revocation"
        ));
        assert!(!result_contains(
            &device_two_rows,
            "device-one-after-revocation"
        ));

        let connection = unselected_endpoint
            .connect(server_two_id, DATA_ALPN)
            .await
            .expect("approved but unselected Device connects to the Storage protocol");
        let (mut send, mut receive) = connection
            .open_bi()
            .await
            .expect("open forged database stream");
        send.write_all(&[DATABASE_STREAM_KIND])
            .await
            .expect("send database protocol marker");
        let handshake = json!({
            "resource": {
                "owner_subject": user_one.to_string(),
                "application_id": application.to_string(),
                "database_id": user_one_resource,
                "kind": "sql"
            },
            "deleted": false
        });
        let handshake = handshake.to_string();
        let handshake_length =
            u32::try_from(handshake.len()).expect("test handshake fits the 32-bit length prefix");
        send.write_all(&handshake_length.to_be_bytes())
            .await
            .expect("send handshake frame length");
        send.write_all(handshake.as_bytes())
            .await
            .expect("send forged Resource claim");
        send.finish().expect("finish forged handshake");
        let mut acknowledgement = [0; 2];
        let acknowledgement_result = timeout(
            Duration::from_secs(5),
            receive.read_exact(&mut acknowledgement),
        )
        .await;
        assert!(
            matches!(acknowledgement_result, Ok(Err(_))),
            "Storage must reject a handshake claim without current Selection on that peer"
        );

        runtime_one
            .shutdown()
            .await
            .expect("stop first Storage runtime");
        runtime_two
            .shutdown()
            .await
            .expect("stop second Storage runtime");
        endpoint_one.close().await;
        endpoint_two.close().await;
        unselected_endpoint.close().await;
        mock_server.abort();
        drop(database_one);
        drop(database_two);
        fs::remove_dir_all(root).expect("remove test state");
        });
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "the acceptance covers real Storage KV replication and exact deselection"
)]
async fn storage_runtime_replicates_selected_kv_for_multiple_users_and_applications() {
    let root = env::temp_dir().join(format!("storage-kv-replication-selection-{}", Id::now_v7()));
    fs::create_dir_all(&root).expect("create test root");
    let manager = Id::now_v7();
    let management_application = Id::now_v7();
    let user_one = Id::now_v7();
    let user_two = Id::now_v7();
    let application_one = Id::now_v7();
    let application_two = Id::now_v7();
    let device_one = Id::now_v7();
    let device_two = Id::now_v7();

    let database_one = EmbeddedDatabase::open(root.join("device-one/control"))
        .await
        .expect("open first owner database");
    let client_one = database_one.client();
    up(&client_one).await.expect("first Management schema");
    provision_initial_operator(&client_one, manager, management_application)
        .await
        .expect("first Management administrator policy");
    let replica_root_one = root.join("device-one/replicas");
    fs::create_dir_all(&replica_root_one).expect("create first Replica root");
    let seed_runtime = DatabaseRuntime::with_shared_control(
        database_one.storage.clone(),
        client_one,
        replica_root_one,
    )
    .expect("open first Storage database runtime");
    let namespace_one = KvNamespace {
        user: user_one.to_string(),
        application: application_one,
    };
    let namespace_two = KvNamespace {
        user: user_two.to_string(),
        application: application_two,
    };
    let resource_one = seed_kv(&seed_runtime, &namespace_one, "user-one-app-one").await;
    let resource_two = seed_kv(&seed_runtime, &namespace_two, "user-two-app-two").await;
    assert_ne!(resource_one, resource_two);
    drop(seed_runtime);

    let database_two = EmbeddedDatabase::open(root.join("device-two/control"))
        .await
        .expect("open second owner database");
    database_two
        .database
        .import_history(
            database_one
                .database
                .export_history()
                .await
                .expect("export exact Resource catalog history"),
        )
        .await
        .expect("share exact Resource catalog history");

    let lookup = MemoryLookup::new();
    let endpoint_one = bind_endpoint(&lookup).await;
    let endpoint_two = bind_endpoint(&lookup).await;
    for endpoint in [&endpoint_one, &endpoint_two] {
        lookup.set_endpoint_info(endpoint.addr());
    }
    let server_one = Server::new(endpoint_one.clone(), EndpointIdStore::default());
    let server_two = Server::new(endpoint_two.clone(), EndpointIdStore::default());
    let directory = DeviceDirectory::default();
    for (device_id, endpoint) in [(device_one, &endpoint_one), (device_two, &endpoint_two)] {
        directory.identities.write().await.insert(
            device_id,
            DeviceEndpointIdentity {
                device_id,
                endpoint_id: endpoint.id().to_string(),
                admin_allowed: true,
            },
        );
    }
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Device mock listener");
    let mock_base = format!("http://{}", listener.local_addr().expect("mock address"));
    let mock_router = Router::new()
        .route("/idp/oauth2/token", post(issue_device_token))
        .route(
            "/device/devices/endpoints",
            get(list_approved_device_endpoints),
        )
        .route(
            "/device/devices/endpoints/{endpoint_id}",
            get(lookup_device_endpoint),
        )
        .route(
            "/device/devices/identities/{device_id}",
            get(lookup_device_identity),
        )
        .with_state(directory.clone());
    let mock_server = tokio::spawn(async move {
        axum::serve(listener, mock_router)
            .await
            .expect("serve Device API fixture");
    });

    let root_one = root.join("device-one");
    let root_two = root.join("device-two");
    let runtime_one = build_storage_runtime_with_database(
        &root_one,
        &mock_base,
        server_one,
        &database_one,
        manager,
        management_application,
        user_one,
        user_two,
        application_one,
        true,
    )
    .await;
    let runtime_two = build_storage_runtime_with_database(
        &root_two,
        &mock_base,
        server_two,
        &database_two,
        manager,
        management_application,
        user_one,
        user_two,
        application_one,
        true,
    )
    .await;
    let router_one = runtime_one.router();
    let router_two = runtime_two.router();

    for router in [&router_one, &router_two] {
        select_kv_resource(
            router,
            device_one,
            user_one,
            application_one,
            &resource_one.to_string(),
        )
        .await;
        select_kv_resource(
            router,
            device_two,
            user_one,
            application_one,
            &resource_one.to_string(),
        )
        .await;
        select_kv_resource(
            router,
            device_one,
            user_two,
            application_two,
            &resource_two.to_string(),
        )
        .await;
        select_kv_resource(
            router,
            device_two,
            user_two,
            application_two,
            &resource_two.to_string(),
        )
        .await;
    }

    timeout(Duration::from_secs(10), async {
        while directory.list_requests.load(Ordering::Relaxed) < 2 {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("both Storage runtimes load the approved Device inventory");
    let observer = DatabaseRuntime::with_shared_control(
        database_two.storage.clone(),
        database_two.client(),
        root_two.join("replicas"),
    )
    .expect("observe target KV replicas");
    timeout(Duration::from_secs(30), async {
        for (scope, id) in [
            (&namespace_one, resource_one),
            (&namespace_two, resource_two),
        ] {
            loop {
                if let Ok(Some(copy)) = observer.open_kv_existing(scope, id)
                    && copy
                        .client()
                        .get("replica-proof")
                        .await
                        .is_ok_and(|value| value.is_some())
                {
                    break;
                }
                sleep(Duration::from_millis(100)).await;
            }
        }
    })
    .await
    .expect("both selected KV replicas receive their initial history");
    drop(observer);

    runtime_one
        .shutdown()
        .await
        .expect("stop first Storage scheduler");
    runtime_two
        .shutdown()
        .await
        .expect("stop second Storage runtime after initial replication");
    drop(router_two);

    let second_observer = DatabaseRuntime::with_shared_control(
        database_two.storage.clone(),
        database_two.client(),
        root_two.join("replicas"),
    )
    .expect("observe Device two's local KV Replicas");
    let first_namespace_replica = second_observer
        .open_kv_existing(&namespace_one, resource_one)
        .expect("open User one/Application one KV Replica on Device two")
        .expect("Device two retains the first selected KV Replica");
    assert_eq!(
        first_namespace_replica
            .client()
            .get("replica-proof")
            .await
            .expect("read first User/Application KV history on Device two"),
        Some(KvValue::Text("user-one-app-one".to_owned()))
    );
    let second_namespace_replica = second_observer
        .open_kv_existing(&namespace_two, resource_two)
        .expect("open User two/Application two KV Replica on Device two")
        .expect("Device two retains the second selected KV Replica");
    assert_eq!(
        second_namespace_replica
            .client()
            .get("replica-proof")
            .await
            .expect("read second User/Application KV history on Device two"),
        Some(KvValue::Text("user-two-app-two".to_owned()))
    );
    let baseline = second_namespace_replica
        .export_snapshots()
        .await
        .expect("read committed KV history");
    drop(first_namespace_replica);
    drop(second_namespace_replica);
    drop(second_observer);

    drop(router_one);
    let endpoint_one_key = endpoint_one.secret_key().clone();
    let endpoint_two_key = endpoint_two.secret_key().clone();
    endpoint_one.close().await;
    endpoint_two.close().await;
    let source = DatabaseRuntime::with_shared_control(
        database_one.storage.clone(),
        database_one.client(),
        root_one.join("replicas"),
    )
    .expect("reopen source KV runtime with replication stopped");
    let source_replica = source
        .open_kv_existing(&namespace_two, resource_two)
        .expect("open source KV Resource")
        .expect("source KV Replica");
    source_replica
        .client()
        .set("offline", KvValue::Bool(true), None)
        .await
        .expect("commit with no scheduler subscribed");
    let expected_history = source_replica
        .export_snapshots()
        .await
        .expect("source history");
    assert_eq!(expected_history.len(), baseline.len() + 1);
    drop(source_replica);
    drop(source);
    drop(database_one);
    drop(database_two);
    let database_one = EmbeddedDatabase::open(root_one.join("control"))
        .await
        .expect("reopen source control");
    let database_two = EmbeddedDatabase::open(root_two.join("control"))
        .await
        .expect("reopen target control");
    let endpoint_one = bind_endpoint_with_key(&lookup, endpoint_one_key).await;
    let endpoint_two = bind_endpoint_with_key(&lookup, endpoint_two_key).await;
    for endpoint in [&endpoint_one, &endpoint_two] {
        lookup.set_endpoint_info(endpoint.addr());
    }
    let runtime_one = build_storage_runtime_with_database(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        &database_one,
        manager,
        management_application,
        user_one,
        user_two,
        application_one,
        true,
    )
    .await;
    let router_one = runtime_one.router();
    let runtime_two = build_storage_runtime_with_database(
        &root_two,
        &mock_base,
        Server::new(endpoint_two.clone(), EndpointIdStore::default()),
        &database_two,
        manager,
        management_application,
        user_one,
        user_two,
        application_one,
        true,
    )
    .await;
    let router_two = runtime_two.router();

    for router in [&router_one, &router_two] {
        deselect_kv_resource(
            router,
            device_two,
            user_one,
            application_one,
            &resource_one.to_string(),
        )
        .await;
    }
    sleep(Duration::from_secs(10)).await;

    runtime_one
        .shutdown()
        .await
        .expect("stop first Storage runtime");
    runtime_two
        .shutdown()
        .await
        .expect("stop second Storage runtime");
    drop(router_one);
    drop(router_two);

    let replica_root_one = root_one.join("replicas");
    let replica_root_two = root_two.join("replicas");
    let first_local = DatabaseRuntime::with_shared_control(
        database_one.storage.clone(),
        database_one.client(),
        replica_root_one,
    )
    .expect("reopen first Storage database runtime");
    let second_local = DatabaseRuntime::with_shared_control(
        database_two.storage.clone(),
        database_two.client(),
        replica_root_two,
    )
    .expect("reopen second Storage database runtime");
    let second_replica = second_local
        .open_kv_existing(&namespace_two, resource_two)
        .expect("open selected KV Replica for the other User and Application")
        .expect("selected KV Replica remains on Device two");
    assert_eq!(
        second_replica
            .client()
            .get("replica-proof")
            .await
            .expect("read replicated KV history"),
        Some(KvValue::Text("user-two-app-two".to_owned()))
    );
    assert_eq!(
        second_replica
            .export_snapshots()
            .await
            .expect("read replayed KV history"),
        expected_history,
        "restart fills missing history without adding a new version of the baseline",
    );
    assert!(
        second_local
            .get_kv(&namespace_one, resource_one)
            .expect("deselected KV Resource remains in its namespace")
            .is_some(),
        "deselection must not delete the logical Resource"
    );
    assert!(
        second_local
            .open_kv_existing(&namespace_one, resource_one)
            .is_err(),
        "deselection retires only Device two's KV copy"
    );
    let first_replica = first_local
        .open_kv_existing(&namespace_one, resource_one)
        .expect("source KV Resource remains available")
        .expect("Device one keeps its selected KV Replica");
    assert_eq!(
        first_replica
            .client()
            .get("replica-proof")
            .await
            .expect("read source KV history"),
        Some(KvValue::Text("user-one-app-one".to_owned()))
    );

    drop(first_replica);
    drop(second_replica);
    drop(first_local);
    drop(second_local);
    endpoint_one.close().await;
    endpoint_two.close().await;
    mock_server.abort();
    drop(database_one);
    drop(database_two);
    fs::remove_dir_all(root).expect("remove test state");
}

fn readiness_for<'a>(body: &'a Value, kind: &str, resource_id: &str) -> Option<&'a str> {
    body["readiness"].as_array()?.iter().find_map(|entry| {
        (entry["resourceKind"] == kind && entry["resourceId"] == resource_id)
            .then(|| entry["readiness"].as_str())
            .flatten()
    })
}

async fn get_selections_body(
    router: &Router,
    device_id: Id,
    user_id: Id,
    application_id: Id,
) -> Value {
    let (status, body) = request(
        router,
        "GET",
        &format!(
            "/storage/selections?deviceId={device_id}&userId={user_id}&applicationId={application_id}"
        ),
        "management",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "list selections: {body}");
    body
}

async fn wait_for_readiness(
    router: &Router,
    device_id: Id,
    user_id: Id,
    application_id: Id,
    kind: &str,
    resource_id: &str,
    expected: &str,
) {
    let mut last = Value::Null;
    let reached = timeout(Duration::from_secs(30), async {
        loop {
            let body = get_selections_body(router, device_id, user_id, application_id).await;
            if readiness_for(&body, kind, resource_id) == Some(expected) {
                return;
            }
            last = body;
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    if reached.is_err() {
        panic!(
            "readiness for {kind}:{resource_id} on {device_id} did not reach {expected}; last response: {last}"
        );
    }
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "covers SQL and KV readiness states, disconnected concurrent edit/delete, restart, and reconnect"
)]
async fn storage_runtime_reports_sql_and_kv_readiness_across_restart_and_reconnect() {
    let root = env::temp_dir().join(format!("storage-readiness-{}", Id::now_v7()));
    fs::create_dir_all(&root).expect("create test root");
    let manager = Id::now_v7();
    let management_application = Id::now_v7();
    let user_one = Id::now_v7();
    let user_two = Id::now_v7();
    let application = Id::now_v7();
    let device_one = Id::now_v7();
    let device_two = Id::now_v7();

    let database_one = EmbeddedDatabase::open(root.join("device-one/control"))
        .await
        .expect("open first owner database");
    let client_one = database_one.client();
    up(&client_one).await.expect("first Management schema");
    provision_initial_operator(&client_one, manager, management_application)
        .await
        .expect("first Management administrator policy");

    let replica_root_one = root.join("device-one/replicas");
    fs::create_dir_all(&replica_root_one).expect("create first Replica root");
    let kv_scope = KvNamespace {
        user: user_one.to_string(),
        application,
    };
    let seed_runtime = DatabaseRuntime::with_shared_control(
        database_one.storage.clone(),
        client_one,
        replica_root_one,
    )
    .expect("open seed runtime");
    let kv_id = seed_kv(&seed_runtime, &kv_scope, "initial-kv").await;
    drop(seed_runtime);

    let database_two = EmbeddedDatabase::open(root.join("device-two/control"))
        .await
        .expect("open second owner database");
    database_two
        .database
        .import_history(
            database_one
                .database
                .export_history()
                .await
                .expect("export initial catalog history"),
        )
        .await
        .expect("import initial catalog history");

    let lookup = MemoryLookup::new();
    let endpoint_one = bind_endpoint(&lookup).await;
    let endpoint_two = bind_endpoint(&lookup).await;
    for endpoint in [&endpoint_one, &endpoint_two] {
        lookup.set_endpoint_info(endpoint.addr());
    }
    let directory = DeviceDirectory::default();
    for (device_id, endpoint) in [(device_one, &endpoint_one), (device_two, &endpoint_two)] {
        directory.identities.write().await.insert(
            device_id,
            DeviceEndpointIdentity {
                device_id,
                endpoint_id: endpoint.id().to_string(),
                admin_allowed: true,
            },
        );
    }
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Device mock listener");
    let mock_base = format!("http://{}", listener.local_addr().expect("mock address"));
    let mock_router = Router::new()
        .route("/idp/oauth2/token", post(issue_device_token))
        .route(
            "/device/devices/endpoints",
            get(list_approved_device_endpoints),
        )
        .route(
            "/device/devices/endpoints/{endpoint_id}",
            get(lookup_device_endpoint),
        )
        .route(
            "/device/devices/identities/{device_id}",
            get(lookup_device_identity),
        )
        .with_state(directory.clone());
    let mock_server = tokio::spawn(async move {
        axum::serve(listener, mock_router)
            .await
            .expect("serve Device API fixture");
    });

    let root_one = root.join("device-one");
    let root_two = root.join("device-two");
    let runtime_one = build_storage_runtime_with_database(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        &database_one,
        manager,
        management_application,
        user_one,
        user_two,
        application,
        false,
    )
    .await;
    let router_one = runtime_one.router();
    let sql_id = ensure_database(&router_one, "user-one", "readiness-sql").await;
    let kv_id_str = kv_id.to_string();

    let runtime_two = build_storage_runtime_with_database(
        &root_two,
        &mock_base,
        Server::new(endpoint_two.clone(), EndpointIdStore::default()),
        &database_two,
        manager,
        management_application,
        user_one,
        user_two,
        application,
        false,
    )
    .await;
    let router_two = runtime_two.router();
    assert_eq!(
        ensure_database(&router_two, "user-one", "readiness-sql").await,
        sql_id,
        "creation key resolves the same SQL Resource on both Devices"
    );

    for router in [&router_one, &router_two] {
        for device_id in [device_one, device_two] {
            select_resource(router, device_id, user_one, application, &sql_id).await;
            select_kv_resource(router, device_id, user_one, application, &kv_id_str).await;
        }
    }

    // Remote Device readiness is always unknown; local SQL without data is pending; local KV with data is local.
    let node_one_local = get_selections_body(&router_one, device_one, user_one, application).await;
    assert_eq!(
        readiness_for(&node_one_local, "sql", &sql_id),
        Some("pending")
    );
    assert_eq!(
        readiness_for(&node_one_local, "kv", &kv_id_str),
        Some("local")
    );
    let node_one_remote = get_selections_body(&router_one, device_two, user_one, application).await;
    assert_eq!(
        readiness_for(&node_one_remote, "sql", &sql_id),
        Some("unknown")
    );
    assert_eq!(
        readiness_for(&node_one_remote, "kv", &kv_id_str),
        Some("unknown")
    );
    let node_two_local = get_selections_body(&router_two, device_two, user_one, application).await;
    assert_eq!(
        readiness_for(&node_two_local, "sql", &sql_id),
        Some("pending")
    );
    assert_eq!(
        readiness_for(&node_two_local, "kv", &kv_id_str),
        Some("pending")
    );

    // Seed SQL rows on Node one and confirm local before exchange.
    for stmt in [
        "CREATE TABLE notes (id TEXT PRIMARY KEY, value TEXT NOT NULL)",
        "INSERT INTO notes (id, value) VALUES ('keep', 'base')",
        "INSERT INTO notes (id, value) VALUES ('drop', 'before-delete')",
    ] {
        let (status, body) = execute_sql(&router_one, "user-one", &sql_id, stmt).await;
        assert_eq!(status, StatusCode::OK, "seed SQL: {body}");
    }
    let seeded = get_selections_body(&router_one, device_one, user_one, application).await;
    assert_eq!(readiness_for(&seeded, "sql", &sql_id), Some("local"));

    // Start replication via restart with background tasks enabled.
    let endpoint_one_key = endpoint_one.secret_key().clone();
    let endpoint_two_key = endpoint_two.secret_key().clone();
    runtime_one.shutdown().await.expect("stop node one");
    runtime_two.shutdown().await.expect("stop node two");
    drop(router_one);
    drop(router_two);
    endpoint_one.close().await;
    endpoint_two.close().await;

    let endpoint_one = bind_endpoint_with_key(&lookup, endpoint_one_key.clone()).await;
    let endpoint_two = bind_endpoint_with_key(&lookup, endpoint_two_key.clone()).await;
    for endpoint in [&endpoint_one, &endpoint_two] {
        lookup.set_endpoint_info(endpoint.addr());
    }
    let runtime_one = build_storage_runtime_with_database(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        &database_one,
        manager,
        management_application,
        user_one,
        user_two,
        application,
        true,
    )
    .await;
    let runtime_two = build_storage_runtime_with_database(
        &root_two,
        &mock_base,
        Server::new(endpoint_two.clone(), EndpointIdStore::default()),
        &database_two,
        manager,
        management_application,
        user_one,
        user_two,
        application,
        true,
    )
    .await;
    let router_one = runtime_one.router();
    let router_two = runtime_two.router();

    wait_for_sql_values(
        &router_two,
        "user-one",
        &sql_id,
        "SELECT value FROM notes",
        &["base", "before-delete"],
    )
    .await;
    wait_for_readiness(
        &router_one,
        device_one,
        user_one,
        application,
        "sql",
        &sql_id,
        "synchronized",
    )
    .await;
    wait_for_readiness(
        &router_one,
        device_one,
        user_one,
        application,
        "kv",
        &kv_id_str,
        "synchronized",
    )
    .await;
    wait_for_readiness(
        &router_two,
        device_two,
        user_one,
        application,
        "sql",
        &sql_id,
        "synchronized",
    )
    .await;
    wait_for_readiness(
        &router_two,
        device_two,
        user_one,
        application,
        "kv",
        &kv_id_str,
        "synchronized",
    )
    .await;
    // Node one still cannot verify remote Device two.
    let remote_after_sync =
        get_selections_body(&router_one, device_two, user_one, application).await;
    assert_eq!(
        readiness_for(&remote_after_sync, "sql", &sql_id),
        Some("unknown")
    );
    assert_eq!(
        readiness_for(&remote_after_sync, "kv", &kv_id_str),
        Some("unknown")
    );

    // Stop both nodes, perform disconnected concurrent SQL and KV edits and deletes.
    runtime_one.shutdown().await.expect("stop node one offline");
    runtime_two.shutdown().await.expect("stop node two offline");
    drop(router_one);
    drop(router_two);
    endpoint_one.close().await;
    endpoint_two.close().await;
    drop(database_one);
    drop(database_two);

    let database_one = EmbeddedDatabase::open(root_one.join("control"))
        .await
        .expect("reopen node one control");
    let database_two = EmbeddedDatabase::open(root_two.join("control"))
        .await
        .expect("reopen node two control");
    let sql_uuid: Id = sql_id.parse().expect("sql uuid");
    {
        let rt_one = DatabaseRuntime::with_shared_control(
            database_one.storage.clone(),
            database_one.client(),
            root_one.join("replicas"),
        )
        .expect("open node one offline runtime");
        let sql_one = rt_one
            .open_existing(&kv_scope, sql_uuid)
            .expect("open sql one")
            .expect("sql one exists");
        sql_one
            .client()
            .execute_sql(
                "INSERT INTO notes (id, value) VALUES ('from-one', 'offline-one')",
                None,
            )
            .await
            .expect("insert on node one");
        sql_one
            .client()
            .execute_sql("DELETE FROM notes WHERE id = 'drop'", None)
            .await
            .expect("delete on node one");
        let kv_one = rt_one
            .open_kv_existing(&kv_scope, kv_id)
            .expect("open kv one")
            .expect("kv one exists");
        kv_one
            .client()
            .set("from-one", KvValue::Text("kv-one".into()), None)
            .await
            .expect("kv set on node one");
        kv_one
            .client()
            .delete("replica-proof")
            .await
            .expect("kv delete on node one");
    }
    {
        let rt_two = DatabaseRuntime::with_shared_control(
            database_two.storage.clone(),
            database_two.client(),
            root_two.join("replicas"),
        )
        .expect("open node two offline runtime");
        let sql_two = rt_two
            .open_existing(&kv_scope, sql_uuid)
            .expect("open sql two")
            .expect("sql two exists");
        sql_two
            .client()
            .execute_sql(
                "INSERT INTO notes (id, value) VALUES ('from-two', 'offline-two')",
                None,
            )
            .await
            .expect("insert on node two");
        sql_two
            .client()
            .execute_sql(
                "UPDATE notes SET value = 'updated-two' WHERE id = 'keep'",
                None,
            )
            .await
            .expect("update on node two");
        let kv_two = rt_two
            .open_kv_existing(&kv_scope, kv_id)
            .expect("open kv two")
            .expect("kv two exists");
        kv_two
            .client()
            .set("from-two", KvValue::Text("kv-two".into()), None)
            .await
            .expect("kv set on node two");
    }

    // Restart without replication first: readiness must be local (not synchronized).
    let endpoint_one = bind_endpoint_with_key(&lookup, endpoint_one_key.clone()).await;
    let endpoint_two = bind_endpoint_with_key(&lookup, endpoint_two_key.clone()).await;
    for endpoint in [&endpoint_one, &endpoint_two] {
        lookup.set_endpoint_info(endpoint.addr());
    }
    let runtime_one_cold = build_storage_runtime_with_database(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        &database_one,
        manager,
        management_application,
        user_one,
        user_two,
        application,
        false,
    )
    .await;
    let cold_body = get_selections_body(
        &runtime_one_cold.router(),
        device_one,
        user_one,
        application,
    )
    .await;
    assert_eq!(readiness_for(&cold_body, "sql", &sql_id), Some("local"));
    assert_eq!(readiness_for(&cold_body, "kv", &kv_id_str), Some("local"));
    runtime_one_cold
        .shutdown()
        .await
        .expect("stop cold node one");
    endpoint_one.close().await;

    // Restart both nodes with replication enabled and verify convergence + synchronized readiness.
    let endpoint_one = bind_endpoint_with_key(&lookup, endpoint_one_key).await;
    lookup.set_endpoint_info(endpoint_one.addr());
    let runtime_one = build_storage_runtime_with_database(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        &database_one,
        manager,
        management_application,
        user_one,
        user_two,
        application,
        true,
    )
    .await;
    let runtime_two = build_storage_runtime_with_database(
        &root_two,
        &mock_base,
        Server::new(endpoint_two.clone(), EndpointIdStore::default()),
        &database_two,
        manager,
        management_application,
        user_one,
        user_two,
        application,
        true,
    )
    .await;
    let router_one = runtime_one.router();
    let router_two = runtime_two.router();

    for router in [&router_one, &router_two] {
        wait_for_sql_values(
            router,
            "user-one",
            &sql_id,
            "SELECT value FROM notes",
            &["updated-two", "offline-one", "offline-two"],
        )
        .await;
        let (_, body) = execute_sql(router, "user-one", &sql_id, "SELECT id FROM notes").await;
        assert!(
            !result_contains(&body, "drop"),
            "concurrent delete of 'drop' must propagate: {body}"
        );
    }
    wait_for_readiness(
        &router_one,
        device_one,
        user_one,
        application,
        "sql",
        &sql_id,
        "synchronized",
    )
    .await;
    wait_for_readiness(
        &router_one,
        device_one,
        user_one,
        application,
        "kv",
        &kv_id_str,
        "synchronized",
    )
    .await;
    wait_for_readiness(
        &router_two,
        device_two,
        user_one,
        application,
        "sql",
        &sql_id,
        "synchronized",
    )
    .await;
    wait_for_readiness(
        &router_two,
        device_two,
        user_one,
        application,
        "kv",
        &kv_id_str,
        "synchronized",
    )
    .await;

    runtime_one.shutdown().await.expect("stop node one final");
    runtime_two.shutdown().await.expect("stop node two final");
    drop(router_one);
    drop(router_two);

    for node_root in [&root_one, &root_two] {
        let db = if node_root == &root_one {
            &database_one
        } else {
            &database_two
        };
        let rt = DatabaseRuntime::with_shared_control(
            db.storage.clone(),
            db.client(),
            node_root.join("replicas"),
        )
        .expect("reopen runtime for KV verification");
        let kv = rt
            .open_kv_existing(&kv_scope, kv_id)
            .expect("open converged kv")
            .expect("converged kv exists");
        assert_eq!(
            kv.client().get("from-one").await.expect("get from-one"),
            Some(KvValue::Text("kv-one".into()))
        );
        assert_eq!(
            kv.client().get("from-two").await.expect("get from-two"),
            Some(KvValue::Text("kv-two".into()))
        );
        assert_eq!(
            kv.client()
                .get("replica-proof")
                .await
                .expect("get deleted key"),
            None
        );
    }

    endpoint_one.close().await;
    endpoint_two.close().await;
    mock_server.abort();
    drop(database_one);
    drop(database_two);
    fs::remove_dir_all(root).expect("remove test state");
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "the acceptance covers a real Storage runtime and filesystem copy lifecycle"
)]
async fn storage_runtime_keeps_filesystem_selection_namespace_and_local_residency_distinct() {
    let root = env::temp_dir().join(format!("storage-filesystem-selection-{}", Id::now_v7()));
    fs::create_dir_all(&root).expect("create test root");
    let manager = Id::now_v7();
    let management_application = Id::now_v7();
    let user_one = Id::now_v7();
    let user_two = Id::now_v7();
    let application_one = Id::now_v7();
    let application_two = Id::now_v7();
    let device_id = Id::now_v7();

    let database = EmbeddedDatabase::open(root.join("control"))
        .await
        .expect("open owner database");
    let lookup = MemoryLookup::new();
    let endpoint = bind_endpoint(&lookup).await;
    lookup.set_endpoint_info(endpoint.addr());
    let server = Server::new(endpoint.clone(), EndpointIdStore::default());
    let directory = DeviceDirectory::default();
    directory.identities.write().await.insert(
        device_id,
        DeviceEndpointIdentity {
            device_id,
            endpoint_id: endpoint.id().to_string(),
            admin_allowed: true,
        },
    );
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Device mock listener");
    let mock_base = format!("http://{}", listener.local_addr().expect("mock address"));
    let mock_router = Router::new()
        .route("/idp/oauth2/token", post(issue_device_token))
        .route(
            "/device/devices/endpoints",
            get(list_approved_device_endpoints),
        )
        .route(
            "/device/devices/endpoints/{endpoint_id}",
            get(lookup_device_endpoint),
        )
        .route(
            "/device/devices/identities/{device_id}",
            get(lookup_device_identity),
        )
        .with_state(directory);
    let mock_server = tokio::spawn(async move {
        axum::serve(listener, mock_router)
            .await
            .expect("serve Device API fixture");
    });

    let replica_root = root.join("replicas");
    fs::create_dir_all(&replica_root).expect("create Device Replica root");
    let namespace_one = KvNamespace {
        user: user_one.to_string(),
        application: application_one,
    };
    let namespace_two = KvNamespace {
        user: user_two.to_string(),
        application: application_two,
    };
    let file_systems = ScopedFileSystemRuntime::with_shared(
        database.storage.clone(),
        &replica_root,
        endpoint.id(),
    )
    .expect("open real local filesystem runtime");
    let file_system_one = file_systems
        .create_resource(&namespace_one, Some("User one filesystem".into()))
        .await
        .expect("create first filesystem Resource");
    let file_system_two = file_systems
        .create_resource(&namespace_two, Some("User two filesystem".into()))
        .await
        .expect("create second User/Application filesystem Resource");
    let first_full = file_systems
        .open_resource(&namespace_one, file_system_one.id)
        .await
        .expect("open first Full filesystem Replica");
    first_full
        .write("notes.txt", b"local content")
        .await
        .expect("write Full-residency content");
    drop(first_full);

    let runtime = build_storage_runtime_with_database(
        &root,
        &mock_base,
        server,
        &database,
        manager,
        management_application,
        user_one,
        user_two,
        application_one,
        true,
    )
    .await;
    let router = runtime.router();
    select_file_system_resource(
        &router,
        "one-device runtime",
        device_id,
        user_one,
        application_one,
        &file_system_one.id.as_uuid().to_string(),
    )
    .await;
    select_file_system_resource(
        &router,
        "one-device runtime",
        device_id,
        user_two,
        application_two,
        &file_system_two.id.as_uuid().to_string(),
    )
    .await;
    file_systems
        .register_selected_resource(&namespace_one, file_system_one.id)
        .await
        .expect("register first selected local Replica");
    file_systems
        .register_selected_resource(&namespace_two, file_system_two.id)
        .await
        .expect("register second selected local Replica");

    let first_selection_uri = format!(
        "/storage/selections?deviceId={device_id}&userId={user_one}&applicationId={application_one}"
    );
    let second_selection_uri = format!(
        "/storage/selections?deviceId={device_id}&userId={user_two}&applicationId={application_two}"
    );
    let (status, selected_one) =
        request(&router, "GET", &first_selection_uri, "management", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(selected_one["items"][0]["resourceKind"], "filesystem");
    assert_eq!(
        selected_one["items"][0]["resourceId"],
        file_system_one.id.as_uuid().to_string()
    );
    let (status, selected_two) =
        request(&router, "GET", &second_selection_uri, "management", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(selected_two["items"][0]["userId"], user_two.to_string());
    assert_eq!(
        selected_two["items"][0]["applicationId"],
        application_two.to_string()
    );

    let residency_uri = format!(
        "/storage/filesystems/{}/residency",
        file_system_one.id.as_uuid()
    );
    let (status, _) = request(
        &router,
        "PUT",
        &residency_uri,
        "filesystem-user-one",
        Some(json!({ "mode": "passthrough" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, residency) =
        request(&router, "GET", &residency_uri, "filesystem-user-one", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(residency["mode"], "passthrough");
    drop(file_systems);
    let file_systems = ScopedFileSystemRuntime::with_shared(
        database.storage.clone(),
        &replica_root,
        endpoint.id(),
    )
    .expect("observe current Storage filesystem policy");
    let passthrough = file_systems
        .open_resource(&namespace_one, file_system_one.id)
        .await
        .expect("open Passthrough filesystem Replica");
    assert!(matches!(
        passthrough.write("blocked.txt", b"content").await,
        Err(file_system::Error::PassthroughWrite)
    ));
    assert!(matches!(
        passthrough.read("notes.txt").await,
        Err(file_system::Error::ContentUnavailable)
    ));
    drop(passthrough);
    let (status, selected_after_residency) =
        request(&router, "GET", &first_selection_uri, "management", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(selected_after_residency["items"], selected_one["items"]);

    deselect_file_system_resource(
        &router,
        device_id,
        user_one,
        application_one,
        &file_system_one.id.as_uuid().to_string(),
    )
    .await;
    timeout(Duration::from_secs(10), async {
        loop {
            if file_systems
                .require_local_copy(&namespace_one, file_system_one.id)
                .is_err()
            {
                break;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("Storage retires the deselected local filesystem Replica");
    assert!(
        file_systems
            .list_resources(&namespace_one)
            .await
            .expect("first namespace catalog remains available")
            .iter()
            .any(|resource| resource.id == file_system_one.id),
        "deselection does not tombstone the logical filesystem Resource"
    );
    file_systems
        .require_local_copy(&namespace_two, file_system_two.id)
        .expect("deselection retains the other namespace's local filesystem Replica");
    let (status, first_still_exists) = request(
        &router,
        "GET",
        &format!("/storage/filesystems/{}", file_system_one.id.as_uuid()),
        "filesystem-user-one",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "Resource access remains independent"
    );
    assert_eq!(
        first_still_exists["id"],
        file_system_one.id.as_uuid().to_string()
    );
    let (status, _) = request(&router, "GET", &residency_uri, "filesystem-user-one", None).await;
    assert_eq!(status, StatusCode::CONFLICT, "Residency needs a local copy");
    let (status, still_selected) =
        request(&router, "GET", &second_selection_uri, "management", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(still_selected["items"], selected_two["items"]);
    let (status, deselected) =
        request(&router, "GET", &first_selection_uri, "management", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deselected["items"], json!([]));

    runtime.shutdown().await.expect("stop Storage runtime");
    drop(router);
    drop(file_systems);
    endpoint.close().await;
    mock_server.abort();
    drop(database);
    fs::remove_dir_all(root).expect("remove test state");
}

async fn send_filesystem_frame(send: &mut SendStream, frame: &FileSystemFrame) {
    let bytes = postcard::to_allocvec(frame).expect("encode filesystem frame");
    let len = u32::try_from(bytes.len()).expect("frame length");
    send.write_all(&len.to_be_bytes())
        .await
        .expect("send frame length");
    send.write_all(&bytes).await.expect("send frame");
}

async fn receive_filesystem_frame(receive: &mut RecvStream) -> FileSystemFrame {
    timeout(Duration::from_secs(5), async {
        let mut len = [0; 4];
        receive
            .read_exact(&mut len)
            .await
            .expect("receive frame length");
        let mut bytes = vec![0; u32::from_be_bytes(len) as usize];
        receive.read_exact(&mut bytes).await.expect("receive frame");
        postcard::from_bytes(&bytes).expect("decode filesystem frame")
    })
    .await
    .expect("filesystem response deadline")
}

struct NativeFileSession(SendStream, RecvStream, u64);

impl NativeFileSession {
    async fn request(&mut self, operation: FileOperation) -> FileResponse<EndpointId> {
        self.2 += 1;
        send_filesystem_frame(
            &mut self.0,
            &FileSystemFrame::Request {
                id: self.2,
                operation,
            },
        )
        .await;
        self.response().await
    }

    async fn response(&mut self) -> FileResponse<EndpointId> {
        loop {
            match receive_filesystem_frame(&mut self.1).await {
                FileSystemFrame::Response { id, response } => {
                    assert_eq!(id, self.2);
                    return response;
                }
                FileSystemFrame::MetadataWake | FileSystemFrame::Catalog(_) => (),
                _ => panic!("unexpected filesystem frame"),
            }
        }
    }

    async fn open(&mut self, path: &str) -> (FileHandleId, uuid::Uuid) {
        match self.request(open_file_operation(path)).await {
            FileResponse::Opened {
                handle, revision, ..
            } => (handle, revision),
            response => panic!("open {path}: {response:?}"),
        }
    }

    async fn scan_notes(&mut self, handle: FileHandleId) {
        match self
            .request(FileOperation::Scan {
                handle,
                cursor: None,
                limit: 10,
            })
            .await
        {
            FileResponse::Page(page) => assert_eq!(page.entries[0].path, "notes/notes.txt"),
            response => panic!("scan notes: {response:?}"),
        }
    }
}

fn open_file_operation(path: &str) -> FileOperation {
    FileOperation::Open(OpenRequest {
        path: path.into(),
        revision: None,
    })
}

async fn check_native_session_residency(
    connection: &iroh::endpoint::Connection,
    resource: FileSystemResource,
    router: &Router,
) {
    let id = file_system::FileSystemId::parse(&resource.filesystem_id).expect("Resource ID");
    let residency_uri = format!("/storage/filesystems/{}/residency", resource.filesystem_id);
    let (mut send, mut receive) = connection.open_bi().await.expect("open filesystem stream");
    send.write_all(&[FILESYSTEM_STREAM_KIND])
        .await
        .expect("send filesystem marker");
    send_filesystem_frame(
        &mut send,
        &FileSystemFrame::Hello {
            version: FILESYSTEM_PROTOCOL_VERSION,
            resource,
            deleted: false,
        },
    )
    .await;
    assert!(matches!(
        receive_filesystem_frame(&mut receive).await,
        FileSystemFrame::Hello { .. }
    ));
    let mut session = NativeFileSession(send, receive, 0);
    send_filesystem_frame(
        &mut session.0,
        &FileSystemFrame::Catalog(file_system::CatalogEntry {
            resource: file_system::FileSystemResource {
                id,
                name: Some("renamed filesystem".into()),
            },
            deleted: false,
            revision: 1,
        }),
    )
    .await;

    let (directory, _) = session.open("notes").await;
    session.scan_notes(directory.clone()).await;
    let (temporary, _) = session.open("notes").await;
    assert_eq!(
        session
            .request(FileOperation::Close { handle: temporary })
            .await,
        FileResponse::Closed
    );
    let (file, revision) = session.open("notes/notes.txt").await;
    let read = FileOperation::Read {
        handle: file.clone(),
        offset: 0,
        length: 64,
    };
    assert_eq!(
        session.request(read.clone()).await,
        FileResponse::ReadChunk(bytes::Bytes::from_static(b"metadata-proven-by-offs"))
    );
    assert_eq!(session.response().await, FileResponse::ReadEnd);
    let write = FileOperation::Write {
        handle: file.clone(),
        expected_revision: revision,
        offset: 0,
        data: bytes::Bytes::from_static(b"new"),
    };
    let FileResponse::Written { count: 3, revision } = session.request(write).await else {
        panic!("Full peer write must succeed");
    };
    let (status, body) = request(
        router,
        "PUT",
        &residency_uri,
        "filesystem-user-one",
        Some(json!({"mode": "passthrough"})),
    )
    .await;
    assert!(status.is_success(), "demote source Replica: {body}");
    let denied = FileResponse::Error(FileServiceError::PermissionDenied);
    assert_eq!(
        session
            .request(open_file_operation("notes/notes.txt"))
            .await,
        denied
    );
    assert_eq!(session.request(read).await, denied);
    assert_eq!(
        session
            .request(FileOperation::Write {
                handle: file.clone(),
                expected_revision: revision,
                offset: 0,
                data: bytes::Bytes::from_static(b"blocked"),
            })
            .await,
        denied
    );
    session.scan_notes(directory.clone()).await;
    let (new_directory, _) = session.open("notes").await;
    session.scan_notes(new_directory.clone()).await;
    for handle in [file, directory, new_directory] {
        assert_eq!(
            session.request(FileOperation::Close { handle }).await,
            FileResponse::Closed
        );
    }
}

async fn wait_for_filesystem_name(router: &Router, id: &str, name: &str) {
    timeout(Duration::from_secs(10), async {
        loop {
            let (status, body) = request(
                router,
                "GET",
                &format!("/storage/filesystems/{id}"),
                "filesystem-user-one",
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "exact Resource: {body}");
            assert_eq!(body["id"], id);
            if body["name"] == name {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("exact owner receives the filesystem name");
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "this acceptance proves Storage filesystem metadata policy over real peer runtimes"
)]
async fn storage_runtime_exchanges_filesystem_metadata_only_for_currently_selected_devices() {
    let root = env::temp_dir().join(format!("storage-filesystem-peer-policy-{}", Id::now_v7()));
    fs::create_dir_all(&root).expect("create test root");
    let manager = Id::now_v7();
    let management_application = Id::now_v7();
    let user_one = Id::now_v7();
    let user_two = Id::now_v7();
    let application = Id::now_v7();
    let device_one = Id::now_v7();
    let device_two = Id::now_v7();
    let unselected_device = Id::now_v7();

    let lookup = MemoryLookup::new();
    let endpoint_one = bind_endpoint(&lookup).await;
    let endpoint_two = bind_endpoint(&lookup).await;
    let unselected_endpoint = bind_endpoint(&lookup).await;
    for endpoint in [&endpoint_one, &endpoint_two, &unselected_endpoint] {
        lookup.set_endpoint_info(endpoint.addr());
    }
    let server_one = Server::new(endpoint_one.clone(), EndpointIdStore::default());
    let server_two = Server::new(endpoint_two.clone(), EndpointIdStore::default());
    let server_two_id = endpoint_two.id();

    let directory = DeviceDirectory::default();
    for (device_id, endpoint) in [
        (device_one, &endpoint_one),
        (device_two, &endpoint_two),
        (unselected_device, &unselected_endpoint),
    ] {
        directory.identities.write().await.insert(
            device_id,
            DeviceEndpointIdentity {
                device_id,
                endpoint_id: endpoint.id().to_string(),
                admin_allowed: true,
            },
        );
    }
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Device mock listener");
    let mock_base = format!("http://{}", listener.local_addr().expect("mock address"));
    let mock_router = Router::new()
        .route("/idp/oauth2/token", post(issue_device_token))
        .route(
            "/device/devices/endpoints",
            get(list_approved_device_endpoints),
        )
        .route(
            "/device/devices/endpoints/{endpoint_id}",
            get(lookup_device_endpoint),
        )
        .route(
            "/device/devices/identities/{device_id}",
            get(lookup_device_identity),
        )
        .with_state(directory.clone());
    let mock_server = tokio::spawn(async move {
        axum::serve(listener, mock_router)
            .await
            .expect("serve Device API fixture");
    });

    let root_one = root.join("device-one");
    let root_two = root.join("device-two");
    let database_one = EmbeddedDatabase::open(root_one.join("control"))
        .await
        .expect("open first owner database");
    let database_two = EmbeddedDatabase::open(root_two.join("control"))
        .await
        .expect("open second owner database");
    let mut runtime_one = build_storage_runtime_with_database(
        &root_one,
        &mock_base,
        server_one,
        &database_one,
        manager,
        management_application,
        user_one,
        user_two,
        application,
        false,
    )
    .await;
    let mut runtime_two = build_storage_runtime_with_database(
        &root_two,
        &mock_base,
        server_two,
        &database_two,
        manager,
        management_application,
        user_one,
        user_two,
        application,
        false,
    )
    .await;
    let router_one = runtime_one.router();
    let router_two = runtime_two.router();
    let filesystem_id =
        create_file_system_resource(&router_one, "filesystem-user-one", "selected filesystem")
            .await;
    let namespace = KvNamespace {
        user: user_one.to_string(),
        application,
    };
    register_file_system_replica(
        &database_two,
        &root_two.join("replicas"),
        endpoint_two.id(),
        &namespace,
        &filesystem_id,
    )
    .await;

    let (http_one, http_server_one) = serve_storage_router(router_one.clone()).await;
    let (http_two, http_server_two) = serve_storage_router(router_two.clone()).await;

    for (label, router) in [("source", &router_one), ("target", &router_two)] {
        let (status, resources) = request(
            router,
            "GET",
            "/storage/filesystems",
            "filesystem-user-one",
            None,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "list filesystem catalog on {label}: {resources}"
        );
        assert!(
            resources
                .as_array()
                .is_some_and(|items| items.iter().any(|item| item["id"] == filesystem_id)),
            "exact Resource catalog entry exists on {label}: {resources}"
        );
    }
    for (context, router) in [("source", &router_one), ("target", &router_two)] {
        for device_id in [device_one, device_two] {
            select_file_system_resource(
                router,
                context,
                device_id,
                user_one,
                application,
                &filesystem_id,
            )
            .await;
        }
    }
    let source_directory = storage_socket_request(
        http_one,
        "filesystem-user-one",
        &filesystem_id,
        StorageRequest::CreateDir {
            path: "notes".into(),
        },
    )
    .await;
    assert!(
        matches!(source_directory, StorageResponse::DirectoryCreated { .. }),
        "source directory is created through the public Storage socket: {source_directory:?}"
    );
    let source_write = storage_socket_request(
        http_one,
        "filesystem-user-one",
        &filesystem_id,
        StorageRequest::Write {
            path: "notes/notes.txt".into(),
            content: b"metadata-proven-by-offs".to_vec(),
        },
    )
    .await;
    assert!(
        matches!(source_write, StorageResponse::Written { .. }),
        "source content is written through the public Storage socket: {source_write:?}"
    );
    runtime_one
        .start_background_tasks()
        .expect("start first Storage replication");
    runtime_two
        .start_background_tasks()
        .expect("start second Storage replication");
    timeout(Duration::from_secs(10), async {
        while directory.list_requests.load(Ordering::Relaxed) < 2 {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("both Storage runtimes load the approved Device inventory");
    sleep(Duration::from_millis(100)).await;

    let entry = timeout(Duration::from_secs(30), async {
        loop {
            match storage_socket_request(
                http_two,
                "filesystem-user-one",
                &filesystem_id,
                StorageRequest::Entry {
                    path: "notes".into(),
                },
            )
            .await
            {
                StorageResponse::Entry { entry } => return entry,
                StorageResponse::Error { .. } => sleep(Duration::from_millis(100)).await,
                response => panic!("unexpected Storage metadata response: {response:?}"),
            }
        }
    })
    .await
    .expect("selected filesystem metadata reaches the second Storage runtime");
    assert_eq!(entry.name, "notes");
    assert_eq!(entry.size, 0);
    wait_for_filesystem_name(&router_two, &filesystem_id, "selected filesystem").await;

    let file_entry = storage_socket_request(
        http_two,
        "filesystem-user-one",
        &filesystem_id,
        StorageRequest::Entry {
            path: "notes/notes.txt".into(),
        },
    )
    .await;
    assert!(
        matches!(
            file_entry,
            StorageResponse::Error {
                code: StorageErrorCode::ContentUnavailable
            }
        ),
        "file metadata is present, but Full content is not ready on the second Device: {file_entry:?}"
    );

    // Leave one committed round in both Replicas, then lose all in-memory wakeups.
    runtime_one
        .shutdown()
        .await
        .expect("stop first filesystem scheduler");
    runtime_two
        .shutdown()
        .await
        .expect("stop second filesystem scheduler");
    assert!(matches!(
        storage_socket_request(
            http_one,
            "filesystem-user-one",
            &filesystem_id,
            StorageRequest::CreateDir {
                path: "offline".into()
            },
        )
        .await,
        StorageResponse::DirectoryCreated { .. }
    ));
    let endpoint_one_key = endpoint_one.secret_key().clone();
    let endpoint_two_key = endpoint_two.secret_key().clone();
    http_server_one.abort();
    http_server_two.abort();
    let _ = http_server_one.await;
    let _ = http_server_two.await;
    drop(router_one);
    drop(router_two);
    drop(database_one);
    drop(database_two);
    endpoint_one.close().await;
    endpoint_two.close().await;

    let endpoint_one = bind_endpoint_with_key(&lookup, endpoint_one_key).await;
    let endpoint_two = bind_endpoint_with_key(&lookup, endpoint_two_key).await;
    for endpoint in [&endpoint_one, &endpoint_two] {
        lookup.set_endpoint_info(endpoint.addr());
    }
    let (database_one, runtime_one) = build_storage_runtime(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        manager,
        management_application,
        user_one,
        user_two,
        application,
    )
    .await;
    let (database_two, runtime_two) = build_storage_runtime(
        &root_two,
        &mock_base,
        Server::new(endpoint_two.clone(), EndpointIdStore::default()),
        manager,
        management_application,
        user_one,
        user_two,
        application,
    )
    .await;
    let router_one = runtime_one.router();
    let router_two = runtime_two.router();
    let (http_one, http_server_one) = serve_storage_router(router_one.clone()).await;
    let (http_two, http_server_two) = serve_storage_router(router_two.clone()).await;
    timeout(Duration::from_secs(30), async {
        loop {
            if matches!(
                try_storage_socket_request(
                    http_two,
                    "filesystem-user-one",
                    &filesystem_id,
                    StorageRequest::Entry {
                        path: "offline".into()
                    },
                )
                .await,
                Some(StorageResponse::Entry { .. })
            ) {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("filesystem startup reconciles metadata without a retained wakeup");
    assert_eq!(
        storage_socket_request(
            http_two,
            "filesystem-user-one",
            &filesystem_id,
            StorageRequest::Entry {
                path: "notes".into()
            },
        )
        .await,
        StorageResponse::Entry { entry },
        "the committed metadata entry is unchanged",
    );

    let selected_connection = endpoint_two
        .connect(endpoint_one.id(), DATA_ALPN)
        .await
        .expect("selected Device connects to source Storage");
    check_native_session_residency(
        &selected_connection,
        FileSystemResource {
            owner_subject: user_one.to_string(),
            application_id: application.to_string(),
            filesystem_id: filesystem_id.clone(),
        },
        &router_one,
    )
    .await;
    wait_for_filesystem_name(&router_one, &filesystem_id, "renamed filesystem").await;
    wait_for_filesystem_name(&router_two, &filesystem_id, "renamed filesystem").await;
    let (status, _) = request(
        &router_two,
        "GET",
        &format!("/storage/filesystems/{filesystem_id}"),
        "filesystem-user-two",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a different owner cannot see the catalog record"
    );
    drop(selected_connection);

    let new_directory = StorageRequest::CreateDir {
        path: "after-demotion".into(),
    };
    assert!(matches!(
        storage_socket_request(
            http_two,
            "filesystem-user-one",
            &filesystem_id,
            new_directory
        )
        .await,
        StorageResponse::DirectoryCreated { .. }
    ));
    timeout(Duration::from_secs(30), async {
        loop {
            let entry = storage_socket_request(
                http_one,
                "filesystem-user-one",
                &filesystem_id,
                StorageRequest::Entry {
                    path: "after-demotion".into(),
                },
            )
            .await;
            if matches!(entry, StorageResponse::Entry { .. }) {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("native metadata still imports after demotion");

    select_file_system_resource(
        &router_two,
        "target before current-policy removal",
        unselected_device,
        user_one,
        application,
        &filesystem_id,
    )
    .await;
    deselect_file_system_resource(
        &router_two,
        unselected_device,
        user_one,
        application,
        &filesystem_id,
    )
    .await;
    let unselected_uri = format!(
        "/storage/selections?deviceId={unselected_device}&userId={user_one}&applicationId={application}"
    );
    let (status, current_selection) =
        request(&router_two, "GET", &unselected_uri, "management", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(current_selection["items"], json!([]));

    let connection = unselected_endpoint
        .connect(server_two_id, DATA_ALPN)
        .await
        .expect("approved but unselected Device connects to the Storage protocol");
    let (mut send, mut receive) = connection
        .open_bi()
        .await
        .expect("open forged filesystem stream");
    send.write_all(&[FILESYSTEM_STREAM_KIND])
        .await
        .expect("send filesystem protocol marker");
    send_filesystem_frame(
        &mut send,
        &FileSystemFrame::Hello {
            version: FILESYSTEM_PROTOCOL_VERSION,
            resource: FileSystemResource {
                owner_subject: user_one.to_string(),
                application_id: application.to_string(),
                filesystem_id: filesystem_id.clone(),
            },
            deleted: false,
        },
    )
    .await;
    send.finish().expect("finish forged filesystem Hello");
    let mut acknowledgement = [0; 4];
    let acknowledgement_result = timeout(
        Duration::from_secs(5),
        receive.read_exact(&mut acknowledgement),
    )
    .await;
    assert!(
        matches!(acknowledgement_result, Ok(Err(_))),
        "Storage must reject a valid Hello from an approved Device with no current Selection"
    );
    drop(connection);

    runtime_one
        .shutdown()
        .await
        .expect("stop the source before deletion");
    let resource_uri = format!("/storage/filesystems/{filesystem_id}");
    let (status, _) = request(
        &router_one,
        "DELETE",
        &resource_uri,
        "filesystem-user-one",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = request(
        &router_two,
        "GET",
        &resource_uri,
        "filesystem-user-one",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "peer still has the Resource");

    let source_key = endpoint_one.secret_key().clone();
    http_server_one.abort();
    let _ = http_server_one.await;
    drop(router_one);
    drop(database_one);
    endpoint_one.close().await;
    let endpoint_one = bind_endpoint_with_key(&lookup, source_key.clone()).await;
    lookup.set_endpoint_info(endpoint_one.addr());
    let (database_one, runtime_one) = build_storage_runtime(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        manager,
        management_application,
        user_one,
        user_two,
        application,
    )
    .await;
    timeout(Duration::from_secs(30), async {
        loop {
            let (status, _) = request(
                &router_two,
                "GET",
                &resource_uri,
                "filesystem-user-one",
                None,
            )
            .await;
            if status == StatusCode::NOT_FOUND {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("restart delivers the pending tombstone to the authorized peer");

    let receipts = DatabaseRuntime::with_shared_control(
        database_one.storage.clone(),
        database_one.client(),
        root_one.join("replicas"),
    )
    .expect("open source control store");
    let delivery = serde_json::to_string(&(
        endpoint_one.id(),
        endpoint_two.id(),
        user_one.to_string(),
        application.to_string(),
        "filesystem",
        &filesystem_id,
    ))
    .expect("encode exact tombstone delivery identity");
    timeout(Duration::from_secs(10), async {
        while !receipts
            .tombstone_delivered(&delivery)
            .await
            .expect("read delivery receipt")
        {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("peer acknowledgement becomes durable");
    drop(receipts);

    let target_key = endpoint_two.secret_key().clone();
    runtime_one
        .shutdown()
        .await
        .expect("stop the source after acknowledgement");
    runtime_two
        .shutdown()
        .await
        .expect("stop the target after acknowledgement");
    http_server_two.abort();
    let _ = http_server_two.await;
    drop(router_two);
    drop(database_one);
    drop(database_two);
    endpoint_one.close().await;
    endpoint_two.close().await;

    let endpoint_one = bind_endpoint_with_key(&lookup, source_key).await;
    let endpoint_two = bind_endpoint_with_key(&lookup, target_key).await;
    lookup.set_endpoint_info(endpoint_two.addr());
    let before_restart = directory.endpoint_lookups.load(Ordering::Relaxed);
    let (database_one, runtime_one) = build_storage_runtime(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        manager,
        management_application,
        user_one,
        user_two,
        application,
    )
    .await;
    timeout(Duration::from_secs(10), async {
        while directory.endpoint_lookups.load(Ordering::Relaxed) < before_restart + 3 {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("restarted source checks local and peer Selection");
    assert!(
        timeout(Duration::from_secs(2), endpoint_two.accept())
            .await
            .is_err(),
        "the source must skip acknowledged terminal work after a cold restart",
    );
    runtime_one
        .shutdown()
        .await
        .expect("stop the restarted source");
    endpoint_one.close().await;
    endpoint_two.close().await;
    unselected_endpoint.close().await;
    mock_server.abort();
    drop(database_one);
    fs::remove_dir_all(root).expect("remove test state");
}

async fn selection_readiness(
    router: &Router,
    device_id: Id,
    user_id: Id,
    application_id: Id,
    resource_id: &str,
) -> String {
    let body = get_selections_body(router, device_id, user_id, application_id).await;
    readiness_for(&body, "filesystem", resource_id)
        .expect("matching filesystem readiness entry")
        .to_owned()
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "exercises filesystem readiness, Full materialization, offline mutations, and revocation end to end"
)]
async fn storage_runtime_reports_filesystem_readiness_and_materializes_offline_content() {
    let root = env::temp_dir().join(format!("storage-fs-offline-readiness-{}", Id::now_v7()));
    fs::create_dir_all(&root).expect("create test root");
    let manager = Id::now_v7();
    let management_application = Id::now_v7();
    let user_one = Id::now_v7();
    let user_two = Id::now_v7();
    let application = Id::now_v7();
    let device_one = Id::now_v7();
    let device_two = Id::now_v7();

    let lookup = MemoryLookup::new();
    let endpoint_one = bind_endpoint(&lookup).await;
    let endpoint_two = bind_endpoint(&lookup).await;
    for endpoint in [&endpoint_one, &endpoint_two] {
        lookup.set_endpoint_info(endpoint.addr());
    }
    let key_one = endpoint_one.secret_key().clone();
    let key_two = endpoint_two.secret_key().clone();

    let directory = DeviceDirectory::default();
    for (device_id, endpoint) in [(device_one, &endpoint_one), (device_two, &endpoint_two)] {
        directory.identities.write().await.insert(
            device_id,
            DeviceEndpointIdentity {
                device_id,
                endpoint_id: endpoint.id().to_string(),
                admin_allowed: true,
            },
        );
    }
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Device mock listener");
    let mock_base = format!("http://{}", listener.local_addr().expect("mock address"));
    let mock_router = Router::new()
        .route("/idp/oauth2/token", post(issue_device_token))
        .route(
            "/device/devices/endpoints",
            get(list_approved_device_endpoints),
        )
        .route(
            "/device/devices/endpoints/{endpoint_id}",
            get(lookup_device_endpoint),
        )
        .route(
            "/device/devices/identities/{device_id}",
            get(lookup_device_identity),
        )
        .with_state(directory.clone());
    let mock_server = tokio::spawn(async move {
        axum::serve(listener, mock_router)
            .await
            .expect("serve Device API fixture");
    });

    let root_one = root.join("device-one");
    let root_two = root.join("device-two");
    let database_one = EmbeddedDatabase::open(root_one.join("control"))
        .await
        .expect("open source database");
    let database_two = EmbeddedDatabase::open(root_two.join("control"))
        .await
        .expect("open target database");
    let mut runtime_one = build_storage_runtime_with_database(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        &database_one,
        manager,
        management_application,
        user_one,
        user_two,
        application,
        false,
    )
    .await;
    let mut runtime_two = build_storage_runtime_with_database(
        &root_two,
        &mock_base,
        Server::new(endpoint_two.clone(), EndpointIdStore::default()),
        &database_two,
        manager,
        management_application,
        user_one,
        user_two,
        application,
        false,
    )
    .await;
    let router_one = runtime_one.router();
    let router_two = runtime_two.router();
    let namespace = KvNamespace {
        user: user_one.to_string(),
        application,
    };

    let fs_id =
        create_file_system_resource(&router_one, "filesystem-user-one", "offline-docs").await;
    let revoked_fs_id =
        create_file_system_resource(&router_one, "filesystem-user-one", "revoked-docs").await;
    for id in [&fs_id, &revoked_fs_id] {
        register_file_system_replica(
            &database_two,
            &root_two.join("replicas"),
            endpoint_two.id(),
            &namespace,
            id,
        )
        .await;
        for router in [&router_one, &router_two] {
            for device_id in [device_one, device_two] {
                select_file_system_resource(router, "setup", device_id, user_one, application, id)
                    .await;
            }
        }
    }

    let (http_one, http_server_one) = serve_storage_router(router_one.clone()).await;
    let (http_two, http_server_two) = serve_storage_router(router_two.clone()).await;
    for (path, bytes) in [
        ("notes/a.txt", b"alpha-content".as_slice()),
        ("notes/b.txt", b"beta-content".as_slice()),
    ] {
        assert!(matches!(
            storage_socket_request(
                http_one,
                "filesystem-user-one",
                &fs_id,
                StorageRequest::Write {
                    path: path.into(),
                    content: bytes.to_vec(),
                },
            )
            .await,
            StorageResponse::Written { .. }
        ));
    }

    runtime_one
        .start_background_tasks()
        .expect("start source replication");
    runtime_two
        .start_background_tasks()
        .expect("start target replication");

    wait_for_readiness(
        &router_two,
        device_two,
        user_one,
        application,
        "filesystem",
        &fs_id,
        "incomplete",
    )
    .await;
    assert_eq!(
        selection_readiness(&router_two, device_one, user_one, application, &fs_id).await,
        "unknown"
    );

    // Stop source so Full materialization fails cleanly with 503 and stays incomplete.
    runtime_one.shutdown().await.expect("stop source");
    http_server_one.abort();
    let _ = http_server_one.await;
    drop(router_one);
    drop(database_one);
    endpoint_one.close().await;

    let residency_uri = format!("/storage/filesystems/{fs_id}/residency");
    let (status, _) = request(
        &router_two,
        "PUT",
        &residency_uri,
        "filesystem-user-one",
        Some(json!({ "mode": "full" })),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        selection_readiness(&router_two, device_two, user_one, application, &fs_id).await,
        "incomplete"
    );

    // Restart source, resume Full materialization, and verify synchronized readiness.
    let endpoint_one = bind_endpoint_with_key(&lookup, key_one.clone()).await;
    lookup.set_endpoint_info(endpoint_one.addr());
    let (database_one, runtime_one) = build_storage_runtime(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        manager,
        management_application,
        user_one,
        user_two,
        application,
    )
    .await;
    let router_one = runtime_one.router();
    let (_http_one, http_server_one) = serve_storage_router(router_one.clone()).await;
    timeout(Duration::from_secs(30), async {
        loop {
            let (status, _) = request(
                &router_two,
                "PUT",
                &residency_uri,
                "filesystem-user-one",
                Some(json!({ "mode": "full" })),
            )
            .await;
            if status == StatusCode::NO_CONTENT {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("resume Full materialization succeeds after provider returns");
    wait_for_readiness(
        &router_two,
        device_two,
        user_one,
        application,
        "filesystem",
        &fs_id,
        "synchronized",
    )
    .await;

    // Take provider offline and read materialized bytes from target.
    runtime_one.shutdown().await.expect("stop provider");
    http_server_one.abort();
    let _ = http_server_one.await;
    drop(router_one);
    drop(database_one);
    endpoint_one.close().await;

    for (path, expected) in [
        ("notes/a.txt", b"alpha-content".as_slice()),
        ("notes/b.txt", b"beta-content".as_slice()),
    ] {
        assert_eq!(
            storage_socket_request(
                http_two,
                "filesystem-user-one",
                &fs_id,
                StorageRequest::Read { path: path.into() },
            )
            .await,
            StorageResponse::Read {
                content: expected.to_vec()
            }
        );
    }

    // Offline add, rename, and delete drop readiness to local until reconnect.
    assert!(matches!(
        storage_socket_request(
            http_two,
            "filesystem-user-one",
            &fs_id,
            StorageRequest::Write {
                path: "notes/c.txt".into(),
                content: b"gamma-content".to_vec(),
            },
        )
        .await,
        StorageResponse::Written { .. }
    ));
    assert!(matches!(
        storage_socket_request(
            http_two,
            "filesystem-user-one",
            &fs_id,
            StorageRequest::Rename {
                from: "notes/a.txt".into(),
                to: "notes/a-renamed.txt".into(),
            },
        )
        .await,
        StorageResponse::Renamed
    ));
    assert!(matches!(
        storage_socket_request(
            http_two,
            "filesystem-user-one",
            &fs_id,
            StorageRequest::Delete {
                path: "notes/b.txt".into(),
            },
        )
        .await,
        StorageResponse::Deleted
    ));
    assert_eq!(
        selection_readiness(&router_two, device_two, user_one, application, &fs_id).await,
        "local"
    );

    // Reconnect converges metadata and restores synchronized readiness.
    let endpoint_one = bind_endpoint_with_key(&lookup, key_one.clone()).await;
    lookup.set_endpoint_info(endpoint_one.addr());
    let (database_one, runtime_one) = build_storage_runtime(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        manager,
        management_application,
        user_one,
        user_two,
        application,
    )
    .await;
    let router_one = runtime_one.router();
    let (http_one, http_server_one) = serve_storage_router(router_one.clone()).await;
    timeout(Duration::from_secs(30), async {
        loop {
            let added = storage_socket_request(
                http_one,
                "filesystem-user-one",
                &fs_id,
                StorageRequest::Entry {
                    path: "notes/c.txt".into(),
                },
            )
            .await;
            let renamed = storage_socket_request(
                http_one,
                "filesystem-user-one",
                &fs_id,
                StorageRequest::Entry {
                    path: "notes/a-renamed.txt".into(),
                },
            )
            .await;
            let deleted = storage_socket_request(
                http_one,
                "filesystem-user-one",
                &fs_id,
                StorageRequest::Entry {
                    path: "notes/b.txt".into(),
                },
            )
            .await;
            if matches!(
                added,
                StorageResponse::Error {
                    code: StorageErrorCode::ContentUnavailable
                }
            ) && matches!(
                renamed,
                StorageResponse::Error {
                    code: StorageErrorCode::ContentUnavailable
                }
            ) && matches!(deleted, StorageResponse::Error { .. })
            {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("offline add, rename, and delete converge on reconnect");
    wait_for_readiness(
        &router_two,
        device_two,
        user_one,
        application,
        "filesystem",
        &fs_id,
        "synchronized",
    )
    .await;

    // Source materializes target's offline content using updated providers metadata.
    let (status, _) = request(
        &router_one,
        "PUT",
        &residency_uri,
        "filesystem-user-one",
        Some(json!({ "mode": "full" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        storage_socket_request(
            http_one,
            "filesystem-user-one",
            &fs_id,
            StorageRequest::Read {
                path: "notes/c.txt".into(),
            },
        )
        .await,
        StorageResponse::Read {
            content: b"gamma-content".to_vec()
        }
    );
    assert_eq!(
        storage_socket_request(
            http_one,
            "filesystem-user-one",
            &fs_id,
            StorageRequest::Read {
                path: "notes/a-renamed.txt".into(),
            },
        )
        .await,
        StorageResponse::Read {
            content: b"alpha-content".to_vec()
        }
    );

    // Demote target to Passthrough and verify provider-required readiness.
    let (status, _) = request(
        &router_two,
        "PUT",
        &residency_uri,
        "filesystem-user-one",
        Some(json!({ "mode": "passthrough" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        selection_readiness(&router_two, device_two, user_one, application, &fs_id).await,
        "provider-required"
    );

    // Promote back to Full while provider is online so offline queued revocation write works.
    let (status, _) = request(
        &router_two,
        "PUT",
        &residency_uri,
        "filesystem-user-one",
        Some(json!({ "mode": "full" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Queued offline work is blocked by deselection.
    runtime_one
        .shutdown()
        .await
        .expect("stop source before deselect");
    http_server_one.abort();
    let _ = http_server_one.await;
    drop(router_one);
    drop(database_one);
    endpoint_one.close().await;

    assert!(matches!(
        storage_socket_request(
            http_two,
            "filesystem-user-one",
            &revoked_fs_id,
            StorageRequest::Write {
                path: "queued-deselect.txt".into(),
                content: b"blocked".to_vec(),
            },
        )
        .await,
        StorageResponse::Written { .. }
    ));
    deselect_file_system_resource(
        &router_two,
        device_two,
        user_one,
        application,
        &revoked_fs_id,
    )
    .await;

    let endpoint_one = bind_endpoint_with_key(&lookup, key_one.clone()).await;
    lookup.set_endpoint_info(endpoint_one.addr());
    let (database_one, runtime_one) = build_storage_runtime(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        manager,
        management_application,
        user_one,
        user_two,
        application,
    )
    .await;
    let router_one = runtime_one.router();
    let (http_one, http_server_one) = serve_storage_router(router_one.clone()).await;
    sleep(Duration::from_millis(500)).await;
    assert!(matches!(
        storage_socket_request(
            http_one,
            "filesystem-user-one",
            &revoked_fs_id,
            StorageRequest::Entry {
                path: "queued-deselect.txt".into(),
            },
        )
        .await,
        StorageResponse::Error { .. }
    ));

    // Queued offline work is blocked by learned revocation.
    runtime_one
        .shutdown()
        .await
        .expect("stop source before revoke");
    http_server_one.abort();
    let _ = http_server_one.await;
    drop(router_one);
    drop(database_one);
    endpoint_one.close().await;

    assert!(matches!(
        storage_socket_request(
            http_two,
            "filesystem-user-one",
            &fs_id,
            StorageRequest::Write {
                path: "queued-revoke.txt".into(),
                content: b"blocked".to_vec(),
            },
        )
        .await,
        StorageResponse::Written { .. }
    ));
    directory.identities.write().await.remove(&device_two);

    let endpoint_one = bind_endpoint_with_key(&lookup, key_one).await;
    lookup.set_endpoint_info(endpoint_one.addr());
    let (database_one, runtime_one) = build_storage_runtime(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        manager,
        management_application,
        user_one,
        user_two,
        application,
    )
    .await;
    let router_one = runtime_one.router();
    let (http_one, http_server_one) = serve_storage_router(router_one.clone()).await;
    sleep(Duration::from_millis(500)).await;
    assert!(matches!(
        storage_socket_request(
            http_one,
            "filesystem-user-one",
            &fs_id,
            StorageRequest::Entry {
                path: "queued-revoke.txt".into(),
            },
        )
        .await,
        StorageResponse::Error { .. }
    ));

    runtime_one.shutdown().await.expect("stop source");
    runtime_two.shutdown().await.expect("stop target");
    http_server_one.abort();
    http_server_two.abort();
    let _ = http_server_one.await;
    let _ = http_server_two.await;
    drop(router_one);
    drop(router_two);
    drop(database_one);
    drop(database_two);
    drop(key_two);
    endpoint_one.close().await;
    endpoint_two.close().await;
    mock_server.abort();
    fs::remove_dir_all(root).expect("remove test state");
}
