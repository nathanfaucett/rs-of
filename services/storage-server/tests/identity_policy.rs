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
    assert_eq!(
        lookup("owner").await.expect("initialized key").status(),
        StatusCode::OK
    );
    drop(app);
    fs::remove_dir_all(root).expect("remove isolated data");
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "One Resource lifecycle checks access before and after revocation and deletion"
)]
async fn sql_members_share_the_owner_copy_but_cannot_delete_it() {
    use of_model::storage::{database_resource::DatabaseResource, resource_catalog::ResourceKind};
    use storage_service::{GrantState, MemberRole, ResourceGrant};

    async fn created(response: axum::response::Response) -> DatabaseResource {
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_slice(
            &to_bytes(response.into_body(), 1024)
                .await
                .expect("Resource body"),
        )
        .expect("Resource JSON")
    }

    let root = env::temp_dir().join(format!("storage-members-{}", Id::now_v7()));
    fs::create_dir_all(root.join("replicas")).expect("test Replica root");
    let runtime = Arc::new(
        DatabaseRuntime::new(&root.join("control"), &root.join("replicas")).expect("test runtime"),
    );
    let application = Id::now_v7();
    let other_application = Id::now_v7();
    let app = resource_router(
        RouterState::new("http://storage.local", "endpoint").with_idp_client(IdpClient::local(
            move |token| {
                let mut claims = identity(match token.as_str() {
                    "writer-read" | "other-app" => "writer",
                    _ => &token,
                });
                claims.application_id = if token == "other-app" {
                    other_application
                } else {
                    application
                }
                .to_string();
                if token != "writer-read" {
                    claims.claims.authorization_details = Some(vec![AuthorizationDetail::Storage(
                        StorageAuthorizationDetail {
                            actions: vec![
                                StorageAuthorizationAction::Read,
                                StorageAuthorizationAction::Write,
                            ],
                        },
                    )]);
                }
                async move { Ok(claims) }
            },
        )),
        Some(Arc::clone(&runtime)),
        None,
    );
    let send = |method: Method, uri: String, subject: &str, body: serde_json::Value| {
        app.clone().oneshot(
            Request::builder()
                .method(method)
                .uri(uri)
                .header(AUTHORIZATION, format!("Bearer {subject}"))
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("Storage request"),
        )
    };
    let ensure = |subject| {
        send(
            Method::POST,
            "/storage/databases/ensure".into(),
            subject,
            serde_json::json!({"creationKey": "vault"}),
        )
    };
    let owner = created(ensure("owner").await.expect("owner creates Resource")).await;
    let uri = format!("/storage/databases/{}", owner.id);
    let grants = runtime.catalog().grants();
    for (subject, role) in [
        ("writer", MemberRole::ReadWrite),
        ("reader", MemberRole::ReadOnly),
    ] {
        grants
            .put(
                application,
                ResourceKind::Sql,
                owner.id,
                &ResourceGrant {
                    member_subject: subject.into(),
                    role,
                    public_key: vec![1],
                    wrapped_key: vec![1],
                    state: GrantState::Ready,
                },
            )
            .expect("seed grant");
    }
    let get = |subject| send(Method::GET, uri.clone(), subject, serde_json::Value::Null);
    assert_eq!(
        get("writer").await.expect("member metadata").status(),
        StatusCode::OK
    );
    for subject in ["stranger", "other-app"] {
        let denied = get(subject).await.expect("foreign Resource");
        let missing = send(
            Method::GET,
            format!("/storage/databases/{}", Id::now_v7()),
            subject,
            serde_json::Value::Null,
        )
        .await
        .expect("unknown Resource");
        assert_eq!(denied.status(), StatusCode::NOT_FOUND);
        assert_eq!(denied.status(), missing.status());
    }
    let sql = |subject, query| {
        send(
            Method::POST,
            format!("{uri}/sql"),
            subject,
            serde_json::json!({"statements": [{"sql": query, "params": []}]}),
        )
    };
    assert_eq!(
        sql("owner", "CREATE TABLE records (id TEXT PRIMARY KEY)")
            .await
            .expect("create table")
            .status(),
        StatusCode::OK
    );
    let insert = "INSERT INTO records (id) VALUES ('shared row')";
    for subject in ["reader", "writer-read"] {
        assert_eq!(
            sql(subject, insert).await.expect("write denial").status(),
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        sql("writer", insert).await.expect("member write").status(),
        StatusCode::OK
    );
    for subject in ["owner", "reader", "writer"] {
        let response = sql(subject, "SELECT id FROM records")
            .await
            .expect("read shared row");
        assert_eq!(response.status(), StatusCode::OK);
        let body: serde_json::Value = serde_json::from_slice(
            &to_bytes(response.into_body(), 1024)
                .await
                .expect("SQL body"),
        )
        .expect("SQL JSON");
        assert_eq!(
            body["results"][0]["rows"],
            serde_json::json!([[{"type":"text","value":"shared row"}]])
        );
    }
    let lookup = "/storage/databases/by-creation-key?creation_key=vault";
    assert_eq!(
        send(
            Method::GET,
            lookup.into(),
            "writer",
            serde_json::Value::Null
        )
        .await
        .expect("member key lookup")
        .status(),
        StatusCode::NOT_FOUND
    );
    assert_ne!(
        created(ensure("writer").await.expect("member creates own Resource"))
            .await
            .id,
        owner.id
    );
    let delete = |subject| {
        send(
            Method::DELETE,
            uri.clone(),
            subject,
            serde_json::Value::Null,
        )
    };
    for subject in ["writer", "reader"] {
        assert_eq!(
            delete(subject).await.expect("member delete").status(),
            StatusCode::FORBIDDEN
        );
    }
    for subject in ["stranger", "other-app"] {
        assert_eq!(
            delete(subject)
                .await
                .expect("foreign delete is a no-op")
                .status(),
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(
        get("owner")
            .await
            .expect("owner Resource remains live")
            .status(),
        StatusCode::OK
    );
    grants
        .remove(application, ResourceKind::Sql, owner.id, "writer")
        .expect("revoke grant");
    assert_eq!(
        get("writer").await.expect("revoked member").status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        delete("owner").await.expect("owner delete").status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        get("reader").await.expect("tombstoned Resource").status(),
        StatusCode::NOT_FOUND
    );
    drop((app, grants, runtime));
    fs::remove_dir_all(root).expect("remove test catalog");
}
