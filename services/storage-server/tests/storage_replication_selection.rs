#![cfg(feature = "network")]

use std::{
    collections::HashMap,
    env, fs,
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
use iroh::{Endpoint, address_lookup::MemoryLookup, endpoint::presets};
use iroh_chain::{DATA_ALPN, EndpointIdStore, Server};
use management_service::{
    ManagementService,
    ofdb::{DbPermissionRepo, DbRoleRepo, provision_initial_operator, up},
};
use of_model::storage::namespace::StorageNamespace;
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
use serde_json::{Value, json};
use storage_server::{
    DeviceClient, IdpClient, RouterState, StorageRuntime, build_shared_http_runtime_with_server,
};
use storage_service::database_runtime::DatabaseRuntime;
use tokio::{
    net::TcpListener,
    sync::RwLock,
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

const DATABASE_STREAM_KIND: u8 = 1;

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
    directory
        .identities
        .read()
        .await
        .values()
        .find(|identity| identity.endpoint_id == endpoint_id)
        .cloned()
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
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
    runtime
        .start_background_tasks()
        .expect("start Storage replication");
    runtime
}

async fn bind_endpoint(lookup: &MemoryLookup) -> Endpoint {
    Endpoint::builder(presets::Minimal)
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
        "POST",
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

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "the acceptance covers the composed public Storage runtime seam"
)]
async fn storage_runtime_replicates_selected_sql_for_multiple_users_and_rejects_forged_claims() {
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
    let endpoint_one = bind_endpoint(&lookup).await;
    let endpoint_two = bind_endpoint(&lookup).await;
    let unselected_endpoint = bind_endpoint(&lookup).await;
    for endpoint in [&endpoint_one, &endpoint_two, &unselected_endpoint] {
        lookup.add_endpoint_info(endpoint.addr());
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
        lookup.add_endpoint_info(endpoint.addr());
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
    sleep(Duration::from_secs(6)).await;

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
    drop(first_namespace_replica);
    drop(second_namespace_replica);
    drop(second_observer);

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
    sleep(Duration::from_millis(300)).await;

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
