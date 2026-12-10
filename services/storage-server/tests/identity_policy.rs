#![cfg(feature = "network")]
#![allow(
    clippy::absolute_paths,
    reason = "Test code uses std and external crates directly"
)]

use std::{
    env, fs,
    future::poll_fn,
    pin::pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    task::Poll,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header::AUTHORIZATION},
    routing::post,
};
use db::adapters::EmbeddedDatabase;
use of_model::contract::{
    authorization_details::{
        AuthorizationDetail, StorageAuthorizationAction, StorageAuthorizationDetail,
    },
    principal_type::PrincipalType,
    standard_claims::StandardClaims,
    token_type::TokenType,
    token_use::TokenUse,
};

use of_model::id::Id;
use of_model::idp::contract::introspection_response::IntrospectionResponse;
use storage_server::{
    DeviceClient, IdpClient, IdpIntrospectionError, RouterState, build_shared_http_runtime,
    resource_router,
};
use storage_service::database_runtime::DatabaseRuntime;
use tokio::{net::TcpListener, sync::Semaphore};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

fn identity(owner: &str) -> IntrospectionResponse {
    IntrospectionResponse {
        claims: StandardClaims {
            r#type: TokenType::Bearer,
            r#use: TokenUse::Access,
            exp: i64::MAX,
            iat: 0,
            nbf: 0,
            iss: "https://idp.example".into(),
            aud: "storage:databases".into(),
            client_id: "application-client".into(),
            sub: owner.into(),
            principal_type: PrincipalType::User,
            resource: Some("storage:databases".into()),
            authorization_details: Some(vec![AuthorizationDetail::Storage(
                StorageAuthorizationDetail {
                    actions: vec![StorageAuthorizationAction::Read],
                },
            )]),
            scope: vec![],
        },
        application_id: Id::now_v7().to_string(),
    }
}

#[tokio::test]
async fn shared_http_runtime_lists_storage_resources_without_replica_sidecars() {
    let root = env::temp_dir().join(format!("storage-shared-http-{}", Id::now_v7()));
    let database = EmbeddedDatabase::open(&root).await.expect("embedded host");
    let data_dir = root.join("storage");
    let endpoint = iroh::SecretKey::generate().public();
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind policy fixture");
    let base = format!("http://{}", listener.local_addr().expect("fixture address"));
    let calls = Arc::new(AtomicUsize::new(0));
    let token_route = Router::new().route(
        "/idp/oauth2/token",
        post({
            let calls = Arc::clone(&calls);
            move || {
                let calls = Arc::clone(&calls);
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    StatusCode::UNAUTHORIZED
                }
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, token_route).await });
    let issuer = format!("{base}/idp");
    let device = DeviceClient::new(
        &format!("{base}/device"),
        &issuer,
        "storage-client",
        "storage-secret",
        &issuer,
        "management-service",
    )
    .expect("configure Device client");
    let claims = identity(&Id::now_v7().to_string());
    let state = RouterState::new("https://storage.example", endpoint.to_string())
        .with_idp_client(IdpClient::local(move |_| {
            let claims = claims.clone();
            async move { Ok(claims) }
        }))
        .with_device_client(device);
    let shutdown = CancellationToken::new();
    let replica_root = data_dir.join("replicas");
    fs::create_dir_all(&replica_root).expect("test Replica root");
    let runtime = build_shared_http_runtime(
        state,
        &data_dir,
        &replica_root,
        "/storage",
        endpoint,
        &database,
        shutdown.clone(),
    )
    .expect("build shared HTTP runtime");

    let response = runtime
        .router()
        .oneshot(
            Request::builder()
                .uri("/storage/databases")
                .header(AUTHORIZATION, "Bearer user-token")
                .body(Body::empty())
                .expect("build database request"),
        )
        .await
        .expect("check Storage authorization");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert!(!data_dir.join("databases").exists());
    assert!(!data_dir.join("filesystems").exists());

    assert!(runtime.data_handler().is_none());
    runtime.shutdown().await.expect("stop shared runtime");
    assert!(shutdown.is_cancelled());
    server.abort();
    drop(database);
    fs::remove_dir_all(root).expect("remove shared data");
}

#[tokio::test]
async fn missing_bearer_is_denied_without_identity_or_policy_work() {
    let client = IdpClient::local(|_| async { panic!("missing bearer must not inspect identity") });
    let response = resource_router(
        RouterState::new(
            "http://storage.local",
            iroh::SecretKey::generate().public().to_string(),
        )
        .with_idp_client(client),
        None,
        None,
    )
    .oneshot(
        Request::builder()
            .uri("/storage/databases")
            .body(Body::empty())
            .expect("missing bearer request"),
    )
    .await
    .expect("missing bearer response");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn database_list_rechecks_token_before_returning_success() {
    let claims = identity("alice");
    let current = Arc::new(Mutex::new(Ok(claims)));
    let gate = Arc::new(Semaphore::new(0));
    let client = IdpClient::local({
        let current = Arc::clone(&current);
        let gate = Arc::clone(&gate);
        let calls = AtomicUsize::new(0);
        move |_| {
            let current = Arc::clone(&current);
            let gate = Arc::clone(&gate);
            let response_recheck = calls.fetch_add(1, Ordering::SeqCst) == 3;
            async move {
                if response_recheck {
                    gate.acquire()
                        .await
                        .expect("release response recheck")
                        .forget();
                }
                current.lock().expect("current token").clone()
            }
        }
    });
    let root = env::temp_dir().join(format!("storage-response-policy-{}", Id::now_v7()));
    std::fs::create_dir_all(root.join("replicas")).expect("test Replica root");
    let app = resource_router(
        RouterState::new(
            "http://storage.local",
            iroh::SecretKey::generate().public().to_string(),
        )
        .with_idp_client(client),
        Some(Arc::new(
            DatabaseRuntime::new(&root.join("control"), &root.join("replicas"))
                .expect("isolated database catalog"),
        )),
        None,
    );
    let request = || {
        Request::builder()
            .uri("/storage/databases")
            .header(AUTHORIZATION, "Bearer valid-token")
            .body(Body::empty())
            .expect("database list request")
    };
    let response = app
        .clone()
        .oneshot(request())
        .await
        .expect("approved database response");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        to_bytes(response.into_body(), 1024)
            .await
            .expect("database list body")
            .as_ref(),
        b"[]"
    );

    let mut pending = pin!(app.clone().oneshot(request()));
    assert!(
        poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx)))
            .await
            .is_pending()
    );
    *current
        .lock()
        .expect("learn token revocation before response") =
        Err(IdpIntrospectionError::InvalidToken);
    gate.add_permits(1);
    let response = pending.await.expect("revoked response completes");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(
        to_bytes(response.into_body(), 1024)
            .await
            .expect("denied response body")
            .is_empty()
    );
    drop(app);
    if root.exists() {
        fs::remove_dir_all(root).expect("remove isolated database catalog");
    }
}

#[tokio::test]
async fn initializing_creation_key_is_unavailable_only_in_the_owner_namespace() {
    let root = env::temp_dir().join(format!("storage-initializing-key-{}", Id::now_v7()));
    let replica_root = root.join("replicas");
    fs::create_dir_all(&replica_root).expect("test Replica root");
    let runtime = Arc::new(
        DatabaseRuntime::new(&root.join("control"), &replica_root)
            .expect("isolated database catalog"),
    );
    let mut owner = identity("owner");
    owner.claims.authorization_details = Some(vec![AuthorizationDetail::Storage(
        StorageAuthorizationDetail {
            actions: vec![
                StorageAuthorizationAction::Read,
                StorageAuthorizationAction::Write,
            ],
        },
    )]);
    let mut other = owner.clone();
    other.claims.sub = "other".into();
    let client = IdpClient::local(move |token| {
        let claims = match token.as_str() {
            "owner" => Ok(owner.clone()),
            "other" => Ok(other.clone()),
            _ => Err(IdpIntrospectionError::InvalidToken),
        };
        async move { claims }
    });
    let app = resource_router(
        RouterState::new(
            "http://storage.local",
            iroh::SecretKey::generate().public().to_string(),
        )
        .with_idp_client(client),
        Some(runtime),
        None,
    );
    let lookup = |token| {
        app.clone().oneshot(
            Request::builder()
                .uri("/storage/databases/by-creation-key?creation_key=exact")
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty())
                .expect("keyed lookup request"),
        )
    };
    let ensure = || {
        app.clone().oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/storage/databases/ensure")
                .header(AUTHORIZATION, "Bearer owner")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"creationKey":"exact"}"#))
                .expect("ensure request"),
        )
    };
    assert_eq!(
        lookup("owner").await.expect("missing key").status(),
        StatusCode::NOT_FOUND
    );
    let databases = replica_root.join("databases");
    fs::create_dir(&databases).expect("create Replica database directory");
    let blocked = databases.join("owner");
    fs::write(&blocked, b"obstruct owner copy creation").expect("block copy creation");
    assert_eq!(
        ensure().await.expect("failed initialization").status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        lookup("owner").await.expect("initializing key").status(),
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        lookup("other").await.expect("another namespace").status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        lookup("denied").await.expect("denied lookup").status(),
        StatusCode::UNAUTHORIZED
    );
    fs::remove_file(blocked).expect("allow initialization again");
    assert_eq!(
        ensure().await.expect("resume initialization").status(),
        StatusCode::OK
    );
    let resource = lookup("owner").await.expect("read owner resource");
    assert_eq!(resource.status(), StatusCode::OK);
    let resource: serde_json::Value = serde_json::from_slice(
        &to_bytes(resource.into_body(), 4096)
            .await
            .expect("resource body"),
    )
    .expect("decode resource");
    let id = resource["id"].as_str().expect("database ID");
    assert_backup_slot_is_owner_scoped(&app, id).await;
    drop(app);
    fs::remove_dir_all(root).expect("remove isolated data");
}

async fn assert_backup_slot_is_owner_scoped(app: &Router, id: &str) {
    let slot = serde_json::json!({"type": "text", "value": "01890f4e-7c00-7000-8000-000000000001"});
    let sql = |token, statements| {
        app.clone().oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(format!("/storage/databases/{id}/sql"))
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({"statements": statements}).to_string(),
                ))
                .expect("SQL request"),
        )
    };
    for byte in [7, 42] {
        let written = sql("owner", serde_json::json!([
            {"sql": "CREATE TABLE IF NOT EXISTS chain_trust_backup (id TEXT PRIMARY KEY, sealed BLOB NOT NULL)", "params": []},
            {"sql": "INSERT INTO chain_trust_backup (id, sealed) VALUES ($1, $2) ON CONFLICT (id) DO UPDATE SET sealed = EXCLUDED.sealed",
             "params": [slot, {"type": "blob", "value": [byte]}]},
        ])).await.expect("write sealed bytes");
        let status = written.status();
        let body = to_bytes(written.into_body(), 4096)
            .await
            .expect("write response body");
        assert_eq!(
            status,
            StatusCode::OK,
            "write {byte}: {}",
            String::from_utf8_lossy(&body)
        );
    }
    let read = serde_json::json!([
        {"sql": "SELECT sealed FROM chain_trust_backup WHERE id = $1", "params": [slot]},
    ]);
    let stored = sql("owner", read.clone()).await.expect("read sealed bytes");
    assert_eq!(stored.status(), StatusCode::OK);
    let stored: serde_json::Value = serde_json::from_slice(
        &to_bytes(stored.into_body(), 4096)
            .await
            .expect("SQL response body"),
    )
    .expect("decode SQL response");
    assert_eq!(
        stored["results"][0]["rows"],
        serde_json::json!([[{"type": "blob", "value": [42]}]])
    );
    assert_eq!(
        sql("other", read)
            .await
            .expect("cross-namespace read")
            .status(),
        StatusCode::NOT_FOUND
    );
}
