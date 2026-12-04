#![cfg(feature = "network")]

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
use of_model::device::contract::device_state::DeviceState;
use of_model::id::Id;
use of_model::idp::contract::introspection_response::IntrospectionResponse;
use storage_server::{
    DeviceClient, DeviceReplicationPolicy, IdpClient, IdpIntrospectionError,
    LocalReplicationAuthorizer, RouterState, build_shared_http_runtime, resource_router,
};
use storage_service::database_runtime::DatabaseRuntime;
use tokio::{net::TcpListener, sync::Semaphore};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

async fn request_status(client: IdpClient, method: Method) -> StatusCode {
    let app = resource_router(
        RouterState::new(
            "http://storage.local",
            iroh::SecretKey::generate().public().to_string(),
        )
        .with_idp_client(client),
        None,
        None,
    );
    app.oneshot(
        Request::builder()
            .method(method)
            .uri("/storage/filesystems")
            .header(AUTHORIZATION, "Bearer user-token")
            .header("content-type", "application/json")
            .body(Body::from("{}"))
            .expect("build storage request"),
    )
    .await
    .expect("storage request must complete")
    .status()
}

#[tokio::test]
async fn identity_failure_returns_without_waiting_for_device_policy() {
    for (identity_error, expected_status) in [
        (
            IdpIntrospectionError::InvalidToken,
            StatusCode::UNAUTHORIZED,
        ),
        (
            IdpIntrospectionError::ServiceUnavailable,
            StatusCode::SERVICE_UNAVAILABLE,
        ),
    ] {
        let gate = Arc::new(Semaphore::new(0));
        let policy = LocalReplicationAuthorizer::new({
            let gate = Arc::clone(&gate);
            move |_| {
                let gate = Arc::clone(&gate);
                async move {
                    gate.acquire()
                        .await
                        .expect("release policy lookup")
                        .forget();
                    Err("policy unavailable".to_owned())
                }
            }
        });
        let client = IdpClient::local(move |_| async move { Err(identity_error) })
            .with_local_device_policy(iroh::SecretKey::generate().public(), policy);

        let mut introspection = pin!(client.introspect("invalid-token"));
        let observed = poll_fn(|cx| Poll::Ready(introspection.as_mut().poll(cx))).await;
        let identity_ready = observed.is_ready();
        let result = match observed {
            Poll::Ready(result) => result,
            Poll::Pending => {
                gate.add_permits(1);
                introspection.await
            }
        };
        assert_eq!(result.err(), Some(identity_error));

        let mut request = pin!(request_status(client.clone(), Method::GET));
        let observed = poll_fn(|cx| Poll::Ready(request.as_mut().poll(cx))).await;
        let http_ready = observed.is_ready();
        let status = match observed {
            Poll::Ready(status) => status,
            Poll::Pending => {
                gate.add_permits(1);
                request.await
            }
        };
        assert_eq!(status, expected_status);
        assert!(
            identity_ready && http_ready,
            "definite {identity_error:?} must not wait for gated policy: \
             introspection_ready={identity_ready}, http_ready={http_ready}"
        );
    }
}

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

fn approved_policy(endpoint: iroh::EndpointId, owner: &str) -> DeviceReplicationPolicy {
    DeviceReplicationPolicy {
        device_id: Id::now_v7(),
        endpoint_id: endpoint,
        owner_subject: owner.into(),
        state: DeviceState::Approved,
        owner_active: true,
        admin_allowed: true,
        resources: vec![],
    }
}

#[tokio::test]
async fn shared_http_runtime_lists_sql_without_device_policy_or_resource_sidecars() {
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
    assert!(runtime.copy_retirement().is_some());
    assert!(runtime.data_handler().is_none());
    runtime.shutdown().await.expect("stop shared runtime");
    assert!(shutdown.is_cancelled());
    server.abort();
    drop(database);
    fs::remove_dir_all(root).expect("remove shared data");
}

#[tokio::test]
async fn valid_identity_waits_for_current_policy_and_observes_learned_denials() {
    let endpoint = iroh::SecretKey::generate().public();
    let owner = Id::now_v7().to_string();
    let response = identity(&owner);
    let baseline = approved_policy(endpoint, &owner);
    let current = Arc::new(Mutex::new(Ok(baseline.clone())));
    let gate = Arc::new(Semaphore::new(0));
    let policy = LocalReplicationAuthorizer::new({
        let current = Arc::clone(&current);
        let gate = Arc::clone(&gate);
        move |_| {
            let current = Arc::clone(&current);
            let gate = Arc::clone(&gate);
            async move {
                gate.acquire()
                    .await
                    .expect("release current policy")
                    .forget();
                current.lock().expect("current policy").clone()
            }
        }
    });
    let client = IdpClient::local(move |_| {
        let response = response.clone();
        async move { Ok(response) }
    })
    .with_local_device_policy(endpoint, policy);

    let mut pending = pin!(client.introspect("valid-token"));
    assert!(
        poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx)))
            .await
            .is_pending()
    );
    gate.add_permits(1);
    assert_eq!(
        pending.await.expect("current approved owner").claims.sub,
        owner
    );

    gate.add_permits(32);
    for denial in 0..7 {
        let mut evidence = baseline.clone();
        match denial {
            0 => evidence.owner_subject = Id::now_v7().to_string(),
            1 => evidence.state = DeviceState::Revoked,
            2 => evidence.owner_active = false,
            3 => evidence.admin_allowed = false,
            4 => evidence.endpoint_id = iroh::SecretKey::generate().public(),
            5 => evidence.device_id = Id::nil(),
            _ => {}
        }
        *current.lock().expect("learn current denial") = if denial == 6 {
            Err("policy unavailable".into())
        } else {
            Ok(evidence)
        };
        assert_eq!(
            client.introspect("valid-token").await.err(),
            Some(IdpIntrospectionError::InvalidToken),
            "denial {denial}"
        );
        assert_eq!(
            request_status(client.clone(), Method::GET).await,
            StatusCode::UNAUTHORIZED
        );
    }
    *current.lock().expect("restore current owner") = Ok(baseline);
    assert_eq!(
        client
            .introspect("valid-token")
            .await
            .expect("restored current owner")
            .claims
            .sub,
        owner
    );
}

#[tokio::test]
async fn missing_bearer_is_denied_without_identity_or_policy_work() {
    let client = IdpClient::local(|_| async { panic!("missing bearer must not inspect identity") })
        .with_local_device_policy(
            iroh::SecretKey::generate().public(),
            LocalReplicationAuthorizer::new(|_| async {
                panic!("missing bearer must not query policy")
            }),
        );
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
            DatabaseRuntime::new(root.join("control"), root.join("replicas"))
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
        DatabaseRuntime::new(root.join("control"), replica_root.clone())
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
