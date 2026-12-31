#![cfg(feature = "network")]
#![allow(
    clippy::absolute_paths,
    reason = "integration test follows storage_replication_selection conventions"
)]

use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
    sync::Arc,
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
use iroh::{Endpoint, SecretKey, address_lookup::MemoryLookup, endpoint::presets};
use iroh_chain::{DATA_ALPN, EndpointIdStore, Server};
use management_service::{
    ManagementService,
    ofdb::{DbPermissionRepo, DbRoleRepo, provision_initial_operator, up},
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
    storage::namespace::StorageNamespace,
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

#[derive(Clone)]
struct Scope {
    user: String,
    application: Id,
}

impl StorageNamespace for Scope {
    fn user_sub(&self) -> &str {
        &self.user
    }

    fn application_id(&self) -> Id {
        self.application
    }
}

#[derive(Clone, Default)]
struct DeviceDirectory {
    identities: Arc<RwLock<HashMap<Id, DeviceEndpointIdentity>>>,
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
    user: Id,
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
            "user".to_owned(),
            introspection(user, application, "storage:databases", true),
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

#[allow(
    clippy::too_many_arguments,
    reason = "matches build_storage_runtime_with_database fixture wiring"
)]
async fn build_runtime(
    root: &Path,
    mock_base: &str,
    server: Server,
    database: &EmbeddedDatabase,
    manager: Id,
    management_application: Id,
    user: Id,
    application: Id,
    start_replication: bool,
) -> StorageRuntime {
    let replica_root = root.join("replicas");
    fs::create_dir_all(&replica_root).expect("create replica root");
    let client = database.client();
    up(&client).await.expect("management schema");
    provision_initial_operator(&client, manager, management_application)
        .await
        .expect("management policy");
    let endpoint_id = server.endpoint().id().to_string();
    let device_client = DeviceClient::new(
        &format!("{mock_base}/device"),
        &format!("{mock_base}/idp"),
        "storage-service",
        "test-secret",
        "https://idp.example",
        MANAGEMENT_APPLICATION_URI,
    )
    .expect("device client");
    let state = RouterState::new(format!("{mock_base}/storage"), endpoint_id)
        .with_idp_client(test_idp_client(
            manager,
            management_application,
            user,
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
    .expect("build storage runtime");
    runtime.set_policy_changes(
        database
            .database
            .sync_changes()
            .expect("subscribe policy changes"),
        |_| true,
    );
    if start_replication {
        runtime
            .start_background_tasks()
            .expect("start background replication");
    }
    runtime
}

async fn bind_endpoint(lookup: &MemoryLookup, key: SecretKey) -> Endpoint {
    Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .alpns(vec![DATA_ALPN.to_vec()])
        .address_lookup(lookup.clone())
        .bind()
        .await
        .expect("bind endpoint")
}

async fn http_request(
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
    let body = body.map_or_else(Body::empty, |value| Body::from(value.to_string()));
    let response = router
        .clone()
        .oneshot(builder.body(body).expect("build request"))
        .await
        .expect("handle request");
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .expect("read body");
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("decode json")
    };
    (status, json)
}

async fn ensure_sql(router: &Router, key: &str) -> String {
    let (status, body) = http_request(
        router,
        "PUT",
        "/storage/databases/ensure",
        "user",
        Some(json!({ "creationKey": key, "name": key })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "ensure SQL: {body}");
    body["id"].as_str().expect("sql id").to_owned()
}

async fn execute_sql(router: &Router, resource_id: &str, sql: &str) -> (StatusCode, Value) {
    http_request(
        router,
        "POST",
        &format!("/storage/databases/{resource_id}/sql"),
        "user",
        Some(json!({ "statements": [{ "sql": sql, "params": [] }] })),
    )
    .await
}

async fn select(router: &Router, device_id: Id, user: Id, application: Id, kind: &str, id: &str) {
    let (status, body) = http_request(
        router,
        "PUT",
        "/storage/selections",
        "management",
        Some(json!({
            "deviceId": device_id,
            "userId": user,
            "applicationId": application,
            "resourceKind": kind,
            "resourceId": id,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "select {kind}:{id}: {body}");
}

async fn get_selections(router: &Router, device_id: Id, user: Id, application: Id) -> Value {
    let (status, body) = http_request(
        router,
        "GET",
        &format!(
            "/storage/selections?deviceId={device_id}&userId={user}&applicationId={application}"
        ),
        "management",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "get selections: {body}");
    body
}

const HUGE_ROWS: usize = 20;

async fn history_revision(
    database: &EmbeddedDatabase,
    root: &Path,
    scope: &Scope,
    resource_id: &str,
) -> [u8; 32] {
    DatabaseRuntime::with_shared_control(
        database.storage.clone(),
        database.client(),
        root.join("replicas"),
    )
    .expect("revision runtime")
    .open_existing(scope, resource_id.parse().expect("sql uuid"))
    .expect("open sql")
    .expect("sql exists")
    .history_revision()
    .await
    .expect("history revision")
}

fn readiness_for<'a>(body: &'a Value, kind: &str, resource_id: &str) -> Option<&'a str> {
    body["readiness"].as_array()?.iter().find_map(|entry| {
        (entry["resourceKind"] == kind && entry["resourceId"] == resource_id)
            .then(|| entry["readiness"].as_str())
            .flatten()
    })
}

async fn wait_for_readiness(
    router: &Router,
    device_id: Id,
    user: Id,
    application: Id,
    kind: &str,
    resource_id: &str,
    expected: &str,
) {
    let mut last = Value::Null;
    let reached = timeout(Duration::from_secs(180), async {
        loop {
            let body = get_selections(router, device_id, user, application).await;
            if readiness_for(&body, kind, resource_id) == Some(expected) {
                return;
            }
            last = body;
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    reached.unwrap_or_else(|_| {
        panic!("readiness for {kind}:{resource_id} did not reach {expected}; last={last}")
    });
}

fn sized_text(prefix: &str, len: usize) -> String {
    const ALPHABET: &[u8; 62] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut state = 0xcbf2_9ce4_8422_2325_u64;
    for byte in prefix.bytes() {
        state ^= u64::from(byte);
        state = state.wrapping_mul(0x0100_0000_01b3);
    }
    if state == 0 {
        state = 0x9e37_79b9_7f4a_7c15;
    }
    let mut out = String::with_capacity(len);
    out.push_str(prefix);
    out.push(':');
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let idx = usize::from(u8::try_from(state % (ALPHABET.len() as u64)).expect("fits u8"));
        out.push(char::from(ALPHABET[idx]));
    }
    out.truncate(len);
    out
}

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new(prefix: &str) -> Self {
        use std::os::unix::fs::DirBuilderExt;
        let path = env::temp_dir().join(format!("{prefix}-{}", Id::now_v7()));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .expect("create private temp root");
        Self { path }
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn assert_no_stage_files(replica_dir: &Path) {
    fn visit(dir: &Path) {
        for entry in fs::read_dir(dir).expect("read replica dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                visit(&path);
            } else {
                assert!(
                    path.extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("redb")),
                    "unexpected leftover stage file: {}",
                    path.display()
                );
            }
        }
    }
    visit(replica_dir);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let canonical_dir = replica_dir.canonicalize().expect("canonical replica dir");
        let entries = fs::read_dir("/proc/self/fd").expect("read /proc/self/fd");
        for entry in entries.flatten() {
            let fd_path = entry.path();
            let Ok(target) = fs::read_link(&fd_path) else {
                continue;
            };
            if !target.starts_with(&canonical_dir) {
                continue;
            }
            if let Ok(meta) = fs::metadata(&fd_path) {
                assert_ne!(
                    meta.nlink(),
                    0,
                    "unexpected open O_TMPFILE descriptor under {}: {}",
                    canonical_dir.display(),
                    target.display()
                );
            }
        }
    }
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "verifies near-bound replication, over-bound isolation, offline edits, and KV generation recovery across restart"
)]
async fn storage_runtime_streams_large_kv_and_isolates_over_limit_sql() {
    let root = TempRoot::new("storage-sync-capacity");
    let manager = Id::now_v7();
    let management_application = Id::now_v7();
    let user = Id::now_v7();
    let application = Id::now_v7();
    let device_one = Id::now_v7();
    let device_two = Id::now_v7();
    let scope = Scope {
        user: user.to_string(),
        application,
    };

    let root_one = root.path.join("node-one");
    let root_two = root.path.join("node-two");
    let db_one = EmbeddedDatabase::open(root_one.join("control"))
        .await
        .expect("open db one");
    up(&db_one.client()).await.expect("schema one");
    provision_initial_operator(&db_one.client(), manager, management_application)
        .await
        .expect("policy one");

    let (near_kv_id, large_kv_id) = {
        fs::create_dir_all(root_one.join("replicas")).expect("create replica root one");
        fs::create_dir_all(root_two.join("replicas")).expect("create replica root two");
        let rt = DatabaseRuntime::with_shared_control(
            db_one.storage.clone(),
            db_one.client(),
            root_one.join("replicas"),
        )
        .expect("seed db runtime");
        let (near_kv, near_db) = rt
            .create_kv(&scope, Some("near-kv".into()))
            .expect("near kv");
        near_db
            .client()
            .set("drop", KvValue::Text(sized_text("kv-drop", 64)), None)
            .await
            .expect("near kv drop seed");
        near_db
            .client()
            .delete("drop")
            .await
            .expect("near kv tombstone");
        near_db
            .client()
            .set(
                "big",
                KvValue::Text(sized_text("near-kv", 1_150 * 1024)),
                None,
            )
            .await
            .expect("near kv big value");

        let (large_kv, large_db) = rt
            .create_kv(&scope, Some("large-kv".into()))
            .expect("large kv");
        large_db
            .client()
            .set(
                "large",
                KvValue::Text(sized_text("large-kv", 1_600 * 1024)),
                None,
            )
            .await
            .expect("set a supported value larger than one frame");
        let error = large_db
            .client()
            .set("large", KvValue::Text("x".repeat(2 * 1024 * 1024)), None)
            .await
            .expect_err("reject an oversized native change");
        assert!(matches!(
            error,
            ofdb_kv::Error::Storage {
                kind: ofdb_kv::ErrorKind::Capacity,
                ..
            }
        ));
        (near_kv.id, large_kv.id)
    };
    let near_kv_str = near_kv_id.to_string();
    let large_kv_str = large_kv_id.to_string();

    let db_two = EmbeddedDatabase::open(root_two.join("control"))
        .await
        .expect("open db two");
    db_two
        .database
        .import_history(
            db_one
                .database
                .export_history()
                .await
                .expect("export control"),
        )
        .await
        .expect("import control");

    let lookup = MemoryLookup::new();
    let key_one = SecretKey::generate();
    let key_two = SecretKey::generate();
    let endpoint_one = bind_endpoint(&lookup, key_one.clone()).await;
    let endpoint_two = bind_endpoint(&lookup, key_two.clone()).await;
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
        .expect("device listener");
    let mock_base = format!("http://{}", listener.local_addr().expect("mock addr"));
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
            .expect("serve mock device API");
    });

    // Provision SQL Resources with replication stopped, then select all four on both Nodes.
    let rt_one = build_runtime(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        &db_one,
        manager,
        management_application,
        user,
        application,
        false,
    )
    .await;
    let rt_two = build_runtime(
        &root_two,
        &mock_base,
        Server::new(endpoint_two.clone(), EndpointIdStore::default()),
        &db_two,
        manager,
        management_application,
        user,
        application,
        false,
    )
    .await;
    let near_sql_id = ensure_sql(&rt_one.router(), "near-sql").await;
    let over_sql_id = ensure_sql(&rt_one.router(), "over-sql").await;
    let huge_sql_id = ensure_sql(&rt_one.router(), "huge-sql").await;
    assert_eq!(ensure_sql(&rt_two.router(), "huge-sql").await, huge_sql_id);
    assert_eq!(ensure_sql(&rt_two.router(), "near-sql").await, near_sql_id);
    assert_eq!(ensure_sql(&rt_two.router(), "over-sql").await, over_sql_id);

    for router in [rt_one.router(), rt_two.router()] {
        for device_id in [device_one, device_two] {
            select(&router, device_id, user, application, "sql", &near_sql_id).await;
            select(&router, device_id, user, application, "sql", &over_sql_id).await;
            select(&router, device_id, user, application, "sql", &huge_sql_id).await;
            select(&router, device_id, user, application, "kv", &near_kv_str).await;
            select(&router, device_id, user, application, "kv", &large_kv_str).await;
        }
    }

    for stmt in [
        "CREATE TABLE notes (id TEXT PRIMARY KEY, body TEXT NOT NULL)",
        "INSERT INTO notes (id, body) VALUES ('drop', 'gone')",
        "DELETE FROM notes WHERE id = 'drop'",
    ] {
        let (status, body) = execute_sql(&rt_one.router(), &near_sql_id, stmt).await;
        assert_eq!(status, StatusCode::OK, "seed near sql: {body}");
    }
    let (status, body) = execute_sql(
        &rt_one.router(),
        &over_sql_id,
        "CREATE TABLE notes (id TEXT PRIMARY KEY, body TEXT NOT NULL)",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "seed over sql schema: {body}");

    rt_one.shutdown().await.expect("stop cold node one");
    rt_two.shutdown().await.expect("stop cold node two");
    endpoint_one.close().await;
    endpoint_two.close().await;

    // Seed large rows directly via DatabaseRuntime because HTTP SQL caps request payloads.
    {
        let rt = DatabaseRuntime::with_shared_control(
            db_one.storage.clone(),
            db_one.client(),
            root_one.join("replicas"),
        )
        .expect("seed large sql runtime");
        let near_sql_uuid: Id = near_sql_id.parse().expect("near sql uuid");
        let near_sql = rt
            .open_existing(&scope, near_sql_uuid)
            .expect("open near sql")
            .expect("near sql exists");
        near_sql
            .client()
            .execute_sql(
                &format!(
                    "INSERT INTO notes (id, body) VALUES ('big', '{}')",
                    sized_text("near-sql", 1_100 * 1024)
                ),
                None,
            )
            .await
            .expect("seed near sql large row");
        let over_sql_uuid: Id = over_sql_id.parse().expect("over sql uuid");
        let over_sql = rt
            .open_existing(&scope, over_sql_uuid)
            .expect("open over sql")
            .expect("over sql exists");
        over_sql
            .client()
            .execute_sql(
                &format!(
                    "INSERT INTO notes (id, body) VALUES ('big', '{}')",
                    sized_text("over-sql", 1_600 * 1024)
                ),
                None,
            )
            .await
            .expect("seed over sql large row");
        let huge_sql = rt
            .open_existing(&scope, huge_sql_id.parse().expect("huge sql uuid"))
            .expect("open huge sql")
            .expect("huge sql exists");
        huge_sql
            .client()
            .execute_sql(
                "CREATE TABLE notes (id TEXT PRIMARY KEY, body TEXT NOT NULL)",
                None,
            )
            .await
            .expect("seed huge sql schema");
        // More than 64 MiB: one bounded session cannot transfer the whole Replica.
        for index in 0..HUGE_ROWS {
            huge_sql
                .client()
                .execute_sql(
                    &format!(
                        "INSERT INTO notes (id, body) VALUES ('{index}', '{}')",
                        sized_text(&format!("huge-{index}"), 3_800 * 1024)
                    ),
                    None,
                )
                .await
                .expect("seed huge sql row");
        }
    };

    // Start replication.
    let endpoint_one = bind_endpoint(&lookup, key_one.clone()).await;
    let endpoint_two = bind_endpoint(&lookup, key_two.clone()).await;
    for endpoint in [&endpoint_one, &endpoint_two] {
        lookup.set_endpoint_info(endpoint.addr());
    }
    let rt_one = build_runtime(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        &db_one,
        manager,
        management_application,
        user,
        application,
        true,
    )
    .await;
    let rt_two = build_runtime(
        &root_two,
        &mock_base,
        Server::new(endpoint_two.clone(), EndpointIdStore::default()),
        &db_two,
        manager,
        management_application,
        user,
        application,
        true,
    )
    .await;

    let router_one = rt_one.router();
    let router_two = rt_two.router();
    for (router, device) in [(&router_one, device_one), (&router_two, device_two)] {
        wait_for_readiness(
            router,
            device,
            user,
            application,
            "sql",
            &near_sql_id,
            "synchronized",
        )
        .await;
        wait_for_readiness(
            router,
            device,
            user,
            application,
            "kv",
            &near_kv_str,
            "synchronized",
        )
        .await;
        wait_for_readiness(
            router,
            device,
            user,
            application,
            "kv",
            &large_kv_str,
            "synchronized",
        )
        .await;
    }
    // Give the over-limit SQL exchange time to fail while KV remains ready.
    sleep(Duration::from_secs(2)).await;
    // Node 1 and Node 2 both synchronize the 1.6 MiB SQL row over multi-frame StateChunks.
    for (router, device) in [(&router_one, device_one), (&router_two, device_two)] {
        wait_for_readiness(
            router,
            device,
            user,
            application,
            "sql",
            &over_sql_id,
            "synchronized",
        )
        .await;
    }
    timeout(Duration::from_secs(180), async {
        for (router, device) in [(&router_one, device_one), (&router_two, device_two)] {
            while readiness_for(
                &get_selections(router, device, user, application).await,
                "sql",
                &huge_sql_id,
            ) != Some("synchronized")
            {
                sleep(Duration::from_millis(500)).await;
            }
        }
    })
    .await
    .expect("Replica over 64 MiB converges");
    assert_no_stage_files(&root_one.join("replicas"));
    assert_no_stage_files(&root_two.join("replicas"));

    // Node 1 rejects a > 4 MiB local SQL row write before commit, while smaller writes succeed.
    let (too_big_status, _too_big_body) = execute_sql(
        &router_one,
        &over_sql_id,
        &format!(
            "INSERT INTO notes (id, body) VALUES ('too-big', '{}')",
            sized_text("too-big-sql", 4 * 1024 * 1024 + 128)
        ),
    )
    .await;
    assert_ne!(
        too_big_status,
        StatusCode::OK,
        "> 4 MiB SQL write must be rejected"
    );
    let (status, body) = execute_sql(
        &router_one,
        &over_sql_id,
        "INSERT INTO notes (id, body) VALUES ('local-ok', 'small')",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "local write on over_sql: {body}");
    let (status, body) = execute_sql(&router_one, &over_sql_id, "SELECT id FROM notes").await;
    assert_eq!(status, StatusCode::OK, "local read on over_sql: {body}");
    assert!(body.to_string().contains("local-ok"));

    // Stop both Nodes to verify the large value and test offline edits and recreation.
    rt_one.shutdown().await.expect("stop node one offline");
    rt_two.shutdown().await.expect("stop node two offline");
    assert_no_stage_files(&root_one.join("replicas"));
    assert_no_stage_files(&root_two.join("replicas"));
    drop(router_one);
    drop(router_two);
    endpoint_one.close().await;
    endpoint_two.close().await;
    drop(db_one);
    drop(db_two);

    let db_one = EmbeddedDatabase::open(root_one.join("control"))
        .await
        .expect("reopen db one");
    let db_two = EmbeddedDatabase::open(root_two.join("control"))
        .await
        .expect("reopen db two");
    let near_sql_uuid: Id = near_sql_id.parse().expect("near sql uuid");
    {
        let rt = DatabaseRuntime::with_shared_control(
            db_one.storage.clone(),
            db_one.client(),
            root_one.join("replicas"),
        )
        .expect("offline rt one");
        let sql = rt
            .open_existing(&scope, near_sql_uuid)
            .expect("open near sql one")
            .expect("near sql exists");
        sql.client()
            .execute_sql(
                "INSERT INTO notes (id, body) VALUES ('off-one', 'from-one')",
                None,
            )
            .await
            .expect("offline sql insert");
        let near_kv = rt
            .open_kv_existing(&scope, near_kv_id)
            .expect("open near kv one")
            .expect("near kv exists");
        near_kv
            .client()
            .set("off-one", KvValue::Text("kv-one".into()), None)
            .await
            .expect("offline near kv set");
        let large_kv = rt
            .open_kv_existing(&scope, large_kv_id)
            .expect("open large kv one")
            .expect("large kv exists");
        large_kv
            .client()
            .set("local-kv", KvValue::Text("usable".into()), None)
            .await
            .expect("local write on large_kv");
        large_kv
            .client()
            .delete("large")
            .await
            .expect("delete the large value");
        large_kv
            .client()
            .set("large", KvValue::Text("recovered".into()), None)
            .await
            .expect("recreate the key in a new Generation");
    };
    {
        let rt = DatabaseRuntime::with_shared_control(
            db_two.storage.clone(),
            db_two.client(),
            root_two.join("replicas"),
        )
        .expect("offline rt two");
        let large_kv = rt
            .open_kv_existing(&scope, large_kv_id)
            .expect("open the restored large KV Resource")
            .expect("large KV Replica exists");
        assert_eq!(
            large_kv
                .client()
                .get("large")
                .await
                .expect("read restored value"),
            Some(KvValue::Text(sized_text("large-kv", 1_600 * 1024)))
        );

        let sql = rt
            .open_existing(&scope, near_sql_uuid)
            .expect("open near sql two")
            .expect("near sql exists");
        sql.client()
            .execute_sql(
                "INSERT INTO notes (id, body) VALUES ('off-two', 'from-two')",
                None,
            )
            .await
            .expect("offline sql insert two");
        let near_kv = rt
            .open_kv_existing(&scope, near_kv_id)
            .expect("open near kv two")
            .expect("near kv exists");
        near_kv
            .client()
            .set("off-two", KvValue::Text("kv-two".into()), None)
            .await
            .expect("offline near kv set two");
    };
    let huge_one = history_revision(&db_one, &root_one, &scope, &huge_sql_id).await;
    let huge_two = history_revision(&db_two, &root_two, &scope, &huge_sql_id).await;
    assert_eq!(huge_one, huge_two, "Replica over 64 MiB diverged");

    // Restart replication and verify near_sql, near_kv, and recovered large_kv synchronize,
    // and over_sql stays synchronized and readable.
    let endpoint_one = bind_endpoint(&lookup, key_one).await;
    let endpoint_two = bind_endpoint(&lookup, key_two).await;
    for endpoint in [&endpoint_one, &endpoint_two] {
        lookup.set_endpoint_info(endpoint.addr());
    }
    let rt_one = build_runtime(
        &root_one,
        &mock_base,
        Server::new(endpoint_one.clone(), EndpointIdStore::default()),
        &db_one,
        manager,
        management_application,
        user,
        application,
        true,
    )
    .await;
    let rt_two = build_runtime(
        &root_two,
        &mock_base,
        Server::new(endpoint_two.clone(), EndpointIdStore::default()),
        &db_two,
        manager,
        management_application,
        user,
        application,
        true,
    )
    .await;
    let router_one = rt_one.router();
    let router_two = rt_two.router();

    for (router, device) in [(&router_one, device_one), (&router_two, device_two)] {
        wait_for_readiness(
            router,
            device,
            user,
            application,
            "sql",
            &near_sql_id,
            "synchronized",
        )
        .await;
        wait_for_readiness(
            router,
            device,
            user,
            application,
            "kv",
            &near_kv_str,
            "synchronized",
        )
        .await;
        wait_for_readiness(
            router,
            device,
            user,
            application,
            "kv",
            &large_kv_str,
            "synchronized",
        )
        .await;
    }
    sleep(Duration::from_secs(1)).await;
    for (router, device) in [(&router_one, device_one), (&router_two, device_two)] {
        wait_for_readiness(
            router,
            device,
            user,
            application,
            "sql",
            &over_sql_id,
            "synchronized",
        )
        .await;
    }
    let (status, body) = execute_sql(&router_two, &over_sql_id, "SELECT id FROM notes").await;
    assert_eq!(
        status,
        StatusCode::OK,
        "over_sql synced to node two: {body}"
    );
    assert!(body.to_string().contains("local-ok"));
    assert!(body.to_string().contains("big"));
    assert!(!body.to_string().contains("too-big"));
    let (status, body) = execute_sql(&router_one, &over_sql_id, "SELECT id FROM notes").await;
    assert_eq!(status, StatusCode::OK, "over_sql remains readable: {body}");
    assert!(body.to_string().contains("local-ok"));

    rt_one.shutdown().await.expect("final stop one");
    rt_two.shutdown().await.expect("final stop two");
    assert_no_stage_files(&root_one.join("replicas"));
    assert_no_stage_files(&root_two.join("replicas"));
    drop(router_one);
    drop(router_two);
    endpoint_one.close().await;
    endpoint_two.close().await;
    mock_server.abort();

    for node_root in [&root_one, &root_two] {
        let db = if node_root == &root_one {
            &db_one
        } else {
            &db_two
        };
        let rt = DatabaseRuntime::with_shared_control(
            db.storage.clone(),
            db.client(),
            node_root.join("replicas"),
        )
        .expect("verify runtime");
        let near_sql = rt
            .open_existing(&scope, near_sql_uuid)
            .expect("open near sql")
            .expect("near sql exists");
        let rows = near_sql
            .client()
            .execute_sql("SELECT id, body FROM notes ORDER BY id", None)
            .await
            .expect("read merged near sql rows");
        let actual_sql_rows: Vec<_> = rows[0].rows.iter().map(|row| row.values.clone()).collect();
        assert_eq!(
            actual_sql_rows,
            vec![
                vec![
                    ofdb_sql::Value::Text("big".into()),
                    ofdb_sql::Value::Text(sized_text("near-sql", 1_100 * 1024)),
                ],
                vec![
                    ofdb_sql::Value::Text("off-one".into()),
                    ofdb_sql::Value::Text("from-one".into()),
                ],
                vec![
                    ofdb_sql::Value::Text("off-two".into()),
                    ofdb_sql::Value::Text("from-two".into()),
                ],
            ]
        );
        let near_kv = rt
            .open_kv_existing(&scope, near_kv_id)
            .expect("open near kv")
            .expect("near kv exists");
        assert_eq!(
            near_kv.client().get("drop").await.expect("get drop"),
            None,
            "near_kv tombstone must remain absent"
        );
        assert_eq!(
            near_kv.client().get("big").await.expect("get big"),
            Some(KvValue::Text(sized_text("near-kv", 1_150 * 1024)))
        );
        assert_eq!(
            near_kv.client().get("off-one").await.expect("get off-one"),
            Some(KvValue::Text("kv-one".into()))
        );
        assert_eq!(
            near_kv.client().get("off-two").await.expect("get off-two"),
            Some(KvValue::Text("kv-two".into()))
        );
        let large_kv = rt
            .open_kv_existing(&scope, large_kv_id)
            .expect("open large kv")
            .expect("large kv exists");
        assert_eq!(
            large_kv.client().get("large").await.expect("get recovered"),
            Some(KvValue::Text("recovered".into()))
        );
        assert_eq!(
            large_kv
                .client()
                .get("local-kv")
                .await
                .expect("get local-kv"),
            Some(KvValue::Text("usable".into()))
        );
    }

    drop(db_one);
    drop(db_two);
    drop(root);
}
