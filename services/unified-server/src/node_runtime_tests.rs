#![allow(
    clippy::absolute_paths,
    clippy::large_futures,
    reason = "test assertions use fully qualified paths"
)]
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use data_node::{AccountStore, Node, NodeGroup};
use idp_server::{SIGNING_SECRET, read_signing_secret};
use idp_service::repo::EncryptedKeys;
use serde_json::{Value, json};
use tokio::{
    net::TcpListener,
    runtime::Builder,
    time::{Duration, sleep},
};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

use super::{CreateRecord, NodeRuntime};

const BASE: &str = "https://node.test";
const IDP: &str = "https://node.test/idp";
const DEVICE: &str = "https://node.test/device";
const PASSWORD: &str = "test-operator-password";

#[test]
fn create_allows_only_storage_to_introspect_storage_sync() {
    run_on_node_runtime(check_storage_sync_introspection());
}

pub fn run_on_node_runtime(test: impl Future<Output = ()> + Send + 'static) {
    Builder::new_multi_thread()
        .worker_threads(1)
        .thread_stack_size(64 * 1024 * 1024)
        .enable_all()
        .build()
        .expect("Node test runtime")
        .block_on(async {
            tokio::spawn(test).await.expect("Node runtime test");
        });
}

async fn check_storage_sync_introspection() {
    let root = tempfile::tempdir().expect("fresh Node root");
    let mut record = CreateRecord::new("node-operator".into()).expect("Create record");
    let shutdown = CancellationToken::new();
    let managed_root = root.path().join("replicas");
    for password in [Some(PASSWORD), None] {
        let mut runtime = NodeRuntime {
            root: root.path().into(),
            replica_storage: device_service::ReplicaStorage::Managed(managed_root.clone()),
            base: BASE.into(),
            ui: "https://app.node.test".into(),
            client: reqwest::Client::new(),
            database: db::EmbeddedDatabase::open(root.path())
                .await
                .expect("open Node database"),
        };
        if password.is_some() {
            let missing = root.path().join("unavailable-replicas");
            runtime.replica_storage = device_service::ReplicaStorage::Explicit(missing.clone());
            let error = runtime
                .build(&mut record, password, &shutdown, &shutdown)
                .await
                .expect_err("an explicit root must already exist");
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
            assert!(!missing.exists());
            assert!(!managed_root.exists());
            runtime.replica_storage = device_service::ReplicaStorage::Managed(managed_root.clone());
        }
        let (router, storage_runtime) = runtime
            .build(&mut record, password, &shutdown, &shutdown)
            .await
            .expect("start Create runtime");
        assert!(managed_root.is_dir());
        let login = record.login.to_string();
        let user = token(
            &router,
            &[
                ("grant_type", "password"),
                ("client_id", &login),
                ("username", "node-operator"),
                ("password", PASSWORD),
                ("scope", "openid"),
            ],
        )
        .await;
        let sync = exchange(&router, &login, &user, "storage:sync").await;
        let storage = service_token(&router, &record, 2).await;
        let (status, body) = introspect(&router, &storage, &sync).await;
        assert_eq!(status, StatusCode::OK, "Storage sync introspection: {body}");
        assert_eq!(body["claims"]["aud"], "storage:sync");
        assert_eq!(body["claims"]["resource"], "storage:sync");
        assert_eq!(body["claims"]["principal_type"], "user");

        let control = service_token(&router, &record, 1).await;
        assert_eq!(
            introspect(&router, &control, &sync).await.0,
            StatusCode::UNAUTHORIZED
        );
        let device = exchange(&router, &login, &user, DEVICE).await;
        assert_eq!(
            introspect(&router, &storage, &device).await.0,
            StatusCode::UNAUTHORIZED
        );
        storage_runtime
            .shutdown()
            .await
            .expect("stop Create Storage runtime");
    }
    shutdown.cancel();
}

#[test]
fn a_node_that_joins_receives_accounts_policy_and_encrypted_keys() {
    run_on_node_runtime(check_joined_node());
}

async fn check_joined_node() {
    let root = tempfile::tempdir().expect("fresh Node root");
    let mut record = CreateRecord::new("node-operator".into()).expect("Create record");
    let shutdown = CancellationToken::new();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("address"));
    let runtime = NodeRuntime {
        root: root.path().into(),
        replica_storage: device_service::ReplicaStorage::Managed(root.path().join("replicas")),
        base: base.clone(),
        ui: "https://app.node.test".into(),
        client: reqwest::Client::new(),
        database: db::EmbeddedDatabase::open(root.path())
            .await
            .expect("open Node database"),
    };
    let (router, mut storage) = runtime
        .build(&mut record, Some(PASSWORD), &shutdown, &shutdown)
        .await
        .expect("start Create runtime");
    storage.start_background_tasks();
    let server = tokio::spawn(axum::serve(listener, router.clone()).into_future());
    let login = record.login.to_string();
    let user = token(
        &router,
        &[
            ("grant_type", "password"),
            ("client_id", &login),
            ("username", "node-operator"),
            ("password", PASSWORD),
            ("scope", "openid"),
        ],
    )
    .await;
    let token = exchange(&router, &login, &user, &format!("{base}/device")).await;
    let call = async |method: &str, path: &str, body: Value| {
        let request = Request::builder()
            .method(method)
            .uri(format!("/device/devices{path}"))
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("Device request");
        let response = router.clone().oneshot(request).await.expect("response");
        let status = response.status();
        let body = to_bytes(response.into_body(), 32 * 1024).await;
        let body = serde_json::from_slice::<Value>(&body.expect("body")).unwrap_or_default();
        assert!(status.is_success(), "{method} {path}: {status} {body}");
        body
    };
    let find = async |kind: &str, id: &str, field: &str| {
        for _ in 0..600 {
            let list = call("GET", "", Value::Null).await;
            let mut entries = list[kind].as_array().expect("list").iter();
            let entry = entries.find(|entry| entry["id"] == id).expect("entry");
            if !entry[field].is_null() && entry[field] != false {
                return entry[field].clone();
            }
            sleep(Duration::from_millis(100)).await;
        }
        panic!("{kind} never had {field}");
    };

    let invitation = call("POST", "", Value::Null).await;
    let id = invitation["id"].as_str().expect("invitation ID");
    let code = invitation["invitation"].as_str().expect("invitation");
    let other = tempfile::tempdir().expect("other machine");
    let key = iroh::SecretKey::generate();
    let joining = tokio::spawn({
        let (root, key, code) = (other.path().to_owned(), key.clone(), code.to_owned());
        async move { data_node::join(&root, key, &code, "Other").await }
    });
    let asked = find("invitations", id, "request").await;
    let confirm = json!({
        "publicKey": asked["publicKey"], "rule": { "applications": [], "users": [] },
    });
    call("POST", &format!("/{id}/confirm"), confirm).await;
    joining.await.expect("join task").expect("joined");
    let group = NodeGroup::open(other.path(), key).await.expect("group");
    let node = Node::start(other.path(), &group, shutdown.clone())
        .await
        .expect("other Node");
    assert_eq!(find("devices", id, "hasCurrentAccounts").await, true);

    let Some(AccountStore::Kv(keys)) = node.accounts.get(db::Store::SigningKeys) else {
        panic!("no signing keys");
    };
    assert_ne!(keys.client().scan_all().await.expect("keys").len(), 0);
    let secret = read_signing_secret(&root.path().join(SIGNING_SECRET)).expect("secret");
    EncryptedKeys::open(keys.client(), secret).expect("the secret of the services opens the keys");
    EncryptedKeys::open(keys.client(), [1; 32]).expect_err("another secret");
    for (store, query) in [
        (
            db::Store::Identity,
            "SELECT id FROM users WHERE handle = 'node-operator'",
        ),
        (
            db::Store::Policy,
            "SELECT id FROM roles WHERE name = 'admin'",
        ),
    ] {
        let Some(AccountStore::Sql(database)) = node.accounts.get(store) else {
            panic!("no {} store", store.name());
        };
        let result = database.client().execute_sql(query, None).await;
        assert_eq!(result.expect("rows")[0].rows.len(), 1, "{}", store.name());
    }
    shutdown.cancel();
    node.shutdown().await.expect("stop other Node");
    storage.shutdown().await.expect("stop Create runtime");
    server.abort();
}

async fn exchange(router: &Router, login: &str, user: &str, audience: &str) -> String {
    token(
        router,
        &[
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange",
            ),
            ("client_id", login),
            ("subject_token", user),
            (
                "subject_token_type",
                "urn:ietf:params:oauth:token-type:access_token",
            ),
            ("resource", audience),
        ],
    )
    .await
}

async fn service_token(router: &Router, record: &CreateRecord, slot: usize) -> String {
    let (id, secret) = &record.clients[slot];
    token(
        router,
        &[
            ("grant_type", "client_credentials"),
            ("client_id", &id.to_string()),
            ("client_secret", secret),
            ("scope", "idp.token.validate"),
            ("audience", IDP),
        ],
    )
    .await
}

async fn token(router: &Router, form: &[(&str, &str)]) -> String {
    let mut url = reqwest::Url::parse(IDP).expect("IdP URL");
    url.query_pairs_mut().extend_pairs(form);
    let (status, body) = send(
        router,
        Request::post("/idp/oauth2/token")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(url.query().expect("form data").to_owned()))
            .expect("token request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["access_token"].as_str().expect("access token").into()
}

async fn introspect(router: &Router, caller: &str, inspected: &str) -> (StatusCode, Value) {
    send(
        router,
        Request::post("/idp/oauth2/introspect")
            .header("authorization", format!("Bearer {caller}"))
            .header("content-type", "application/json")
            .body(Body::from(json!({ "token": inspected }).to_string()))
            .expect("introspection request"),
    )
    .await
}

async fn send(router: &Router, request: Request<Body>) -> (StatusCode, Value) {
    let response = router.clone().oneshot(request).await.expect("response");
    let status = response.status();
    let body = to_bytes(response.into_body(), 32 * 1024)
        .await
        .expect("response body");
    (
        status,
        serde_json::from_slice(&body).expect("JSON response"),
    )
}
