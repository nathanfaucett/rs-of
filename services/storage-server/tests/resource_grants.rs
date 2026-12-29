#![cfg(feature = "network")]

use std::{env, fs, sync::Arc, time::Duration};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use db::adapters::EmbeddedDatabase;
use futures::{SinkExt as _, StreamExt as _};
use iroh::SecretKey;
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
    id::Id,
    idp::contract::introspection_response::IntrospectionResponse,
};
use ofdb_kv::history::{Message as KvMessage, encode_frame};
use serde_json::{Value, json};
use storage_server::{IdpClient, RouterState, resource_router};
use storage_service::{
    ResourceOwner, database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio::{net::TcpListener, time::timeout};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Error as WebSocketError, Message},
};
use tower::ServiceExt;

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    token: &str,
    body: Value,
) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("request"),
        )
        .await
        .expect("response");
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("response body");
    (
        status,
        if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).expect("JSON response")
        },
    )
}

fn read_write() -> Vec<StorageAuthorizationAction> {
    vec![
        StorageAuthorizationAction::Read,
        StorageAuthorizationAction::Write,
    ]
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "One grant lifecycle establishes the authorization states"
)]
async fn owner_manages_grants_and_members_only_see_and_claim_their_own() {
    let root = env::temp_dir().join(format!("storage-grants-{}", Id::now_v7()));
    let embedded = EmbeddedDatabase::open(&root).await.expect("embedded host");
    let replicas = root.join("replicas");
    fs::create_dir(&replicas).expect("replica root");
    let runtime = DatabaseRuntime::with_shared_control(
        embedded.storage.clone(),
        embedded.database.client(),
        replicas,
    )
    .expect("database runtime");
    let application_id = Id::now_v7();
    let foreign_application = Id::now_v7();
    let owner = ResourceOwner {
        user_sub: "owner".into(),
        application_id,
    };
    let (db, _) = runtime.create(&owner, None).expect("owner database");
    let idp = IdpClient::local(move |token| async move {
        let (subject, application, audience, actions) = match token.as_str() {
            "foreign" => (
                "alice".into(),
                foreign_application,
                "storage:databases",
                read_write(),
            ),
            "alice-reader" => (
                "alice".into(),
                application_id,
                "storage:databases",
                vec![StorageAuthorizationAction::Read],
            ),
            "wrong-audience" => ("owner".into(), application_id, "storage:kv", read_write()),
            _ => (token, application_id, "storage:databases", read_write()),
        };
        Ok(IntrospectionResponse {
            claims: StandardClaims {
                r#type: TokenType::Bearer,
                r#use: TokenUse::Access,
                exp: i64::MAX,
                iat: 0,
                nbf: 0,
                iss: "https://idp.example".into(),
                aud: audience.into(),
                client_id: "app".into(),
                sub: subject,
                principal_type: PrincipalType::User,
                resource: Some(audience.into()),
                scope: vec![],
                authorization_details: Some(vec![AuthorizationDetail::Storage(
                    StorageAuthorizationDetail { actions },
                )]),
            },
            application_id: application.to_string(),
        })
    });
    let state = RouterState::new(
        "https://storage.example",
        SecretKey::generate().public().to_string(),
    )
    .with_idp_client(idp);
    let app = resource_router(state, Some(Arc::new(runtime)), None);
    let all = "/storage/grants/sql";
    let resource = format!("{all}/{}", db.id);
    let unknown = format!("{all}/{}", Id::now_v7());
    let claim = format!("{resource}/claim");
    let public_key = format!("{resource}/public-key");
    let wrapped_key = format!("{resource}/wrapped-key");
    let revoke = format!("{resource}/members/alice");
    let no_body = Value::Null;
    let grant = |member, role| json!({"memberSubject": member, "role": role});
    assert_eq!(
        call(&app, "PUT", &resource, "owner", grant("alice", "read-only"))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, "PUT", &resource, "owner", grant("bob", "read-write"))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(
            &app,
            "PUT",
            &resource,
            "owner",
            grant("owner", "read-write")
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    for token in ["alice", "stranger", "foreign"] {
        let denied = call(&app, "GET", &resource, token, no_body.clone()).await;
        assert_eq!(
            denied,
            call(&app, "GET", &unknown, token, no_body.clone()).await
        );
        assert_eq!(denied.0, StatusCode::NOT_FOUND);
        assert_eq!(
            call(&app, "DELETE", &revoke, token, no_body.clone()).await,
            denied
        );
        assert_eq!(
            call(&app, "PUT", &resource, token, grant("other", "read-write")).await,
            denied
        );
    }
    let (status, grants) = call(&app, "GET", &resource, "owner", no_body.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(grants.as_array().expect("owner grants").len(), 2);
    for member in grants.as_array().expect("owner grants") {
        assert_eq!(member["state"], "pending");
        assert_eq!(member["publicKey"], "");
        assert_eq!(member["wrappedKey"], "");
    }
    assert_eq!(
        call(&app, "GET", all, "owner", no_body.clone()).await.1,
        grants
    );
    assert_eq!(
        call(&app, "GET", all, "foreign", no_body.clone()).await.1,
        json!([])
    );
    assert_eq!(
        call(&app, "GET", all, "wrong-audience", no_body.clone())
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&app, "PUT", &claim, "alice-reader", no_body.clone())
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, "PUT", &claim, "alice", no_body.clone()).await.0,
        StatusCode::CONFLICT,
        "a pending grant is not ready to claim"
    );
    assert_eq!(
        call(
            &app,
            "PUT",
            &wrapped_key,
            "owner",
            json!({"memberSubject":"alice", "wrappedKey":"AQI="})
        )
        .await
        .0,
        StatusCode::CONFLICT,
        "the member submits no public key yet"
    );
    assert_eq!(
        call(
            &app,
            "PUT",
            &public_key,
            "stranger",
            json!({"publicKey":"AQQ="})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app, "PUT", &public_key, "alice", json!({"publicKey":"?"}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(
            &app,
            "PUT",
            &public_key,
            "alice",
            json!({"publicKey":"AQQ="})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(
            &app,
            "PUT",
            &wrapped_key,
            "owner",
            json!({"memberSubject":"bob", "wrappedKey":"AQI="})
        )
        .await
        .0,
        StatusCode::CONFLICT,
        "bob submitted no public key"
    );
    assert_eq!(
        call(
            &app,
            "PUT",
            &wrapped_key,
            "owner",
            json!({"memberSubject":"stranger", "wrappedKey":"AQI="})
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &app,
            "PUT",
            &wrapped_key,
            "owner",
            json!({"memberSubject":"alice", "wrappedKey":"AQI="})
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(
            &app,
            "PUT",
            &public_key,
            "alice",
            json!({"publicKey":"AQQ="})
        )
        .await
        .0,
        StatusCode::CONFLICT,
        "a ready grant keeps its key material"
    );
    assert_eq!(
        call(&app, "PUT", &claim, "alice", no_body.clone()).await.0,
        StatusCode::NO_CONTENT
    );
    let (status, own) = call(&app, "GET", all, "alice", no_body.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        own,
        json!([{"ownerSubject":"owner", "resourceId":db.id, "memberSubject":"alice", "role":"read-only", "publicKey":"AQQ=", "wrappedKey":"AQI=", "state":"claimed"}])
    );
    assert_eq!(
        call(&app, "GET", all, "bob", no_body.clone()).await.1[0]["wrappedKey"],
        ""
    );
    assert_eq!(
        call(&app, "PUT", &claim, "alice", no_body.clone()).await.0,
        StatusCode::CONFLICT,
        "a claimed grant cannot claim again"
    );
    assert_eq!(
        call(&app, "DELETE", &revoke, "owner", no_body.clone())
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, "GET", all, "alice", no_body.clone()).await.1,
        json!([])
    );
    assert_eq!(
        call(&app, "PUT", &claim, "alice", no_body).await.0,
        StatusCode::NOT_FOUND
    );
    drop(app);
    drop(embedded);
    fs::remove_dir_all(root).expect("remove test root");
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "One fixture verifies shared access across Storage routes and sockets"
)]
async fn kv_and_filesystem_member_access() {
    let root = env::temp_dir().join(format!("storage-member-access-{}", Id::now_v7()));
    let replicas = root.join("replicas");
    fs::create_dir_all(&replicas).expect("replica root");
    let databases =
        Arc::new(DatabaseRuntime::new(&root.join("db"), &replicas).expect("database runtime"));
    let endpoint = SecretKey::generate().public();
    let files = Arc::new(
        ScopedFileSystemRuntime::new(root.join("files"), &replicas, endpoint)
            .expect("filesystem runtime"),
    );
    let application_id = Id::now_v7();
    let idp = IdpClient::local(move |token| async move {
        let (subject, kind) = token.split_once(':').expect("test token");
        let audience = format!("storage:{kind}");
        Ok(IntrospectionResponse {
            claims: StandardClaims {
                r#type: TokenType::Bearer,
                r#use: TokenUse::Access,
                exp: i64::MAX,
                iat: 0,
                nbf: 0,
                iss: "https://idp.example".into(),
                aud: audience.clone(),
                client_id: "app".into(),
                sub: subject.into(),
                principal_type: PrincipalType::User,
                resource: Some(audience),
                authorization_details: Some(vec![AuthorizationDetail::Storage(
                    StorageAuthorizationDetail {
                        actions: read_write(),
                    },
                )]),
                scope: vec![],
            },
            application_id: application_id.to_string(),
        })
    });
    let app = resource_router(
        RouterState::new("https://storage.example", endpoint.to_string()).with_idp_client(idp),
        Some(databases),
        Some(files),
    );
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("test listener");
    let addr = listener.local_addr().expect("test address");
    let server = tokio::spawn(axum::serve(listener, app.clone()).into_future());
    for (kind, collection, create) in [
        ("kv", "kv", "/storage/kv"),
        ("filesystem", "filesystems", "/storage/filesystems"),
    ] {
        let owner = format!("owner:{collection}");
        let member = format!("member:{collection}");
        let stranger = format!("stranger:{collection}");
        let (status, resource) = call(
            &app,
            "POST",
            create,
            &owner,
            json!({"name":"Owner resource"}),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let id = resource["id"].as_str().expect("resource ID");
        let grant = format!("/storage/grants/{kind}/{id}");
        assert_eq!(
            call(
                &app,
                "PUT",
                &grant,
                &owner,
                json!({"memberSubject":"member","role":"read-only"})
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        let path = format!("/storage/{collection}/{id}");
        let (status, detail) = call(&app, "GET", &path, &member, Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{kind} member read");
        assert_eq!(detail["name"], "Owner resource");
        assert_eq!(
            call(&app, "DELETE", &path, &member, Value::Null).await.0,
            StatusCode::FORBIDDEN
        );
        for method in ["GET", "DELETE"] {
            assert_eq!(
                call(&app, method, &path, &stranger, Value::Null).await.0,
                StatusCode::NOT_FOUND
            );
        }
        if kind == "filesystem" {
            let socket_url =
                |token| format!("ws://{addr}/storage?access_token={token}&filesystem_id={id}");
            let (mut socket, _) = connect_async(socket_url(&owner))
                .await
                .expect("owner socket");
            socket
                .send(Message::Text(
                    json!({"type":"write", "path":"data", "content":[42]})
                        .to_string()
                        .into(),
                ))
                .await
                .expect("write request");
            let response = socket
                .next()
                .await
                .expect("write response")
                .expect("write frame");
            assert_eq!(
                serde_json::from_str::<Value>(response.to_text().expect("JSON frame"))
                    .expect("JSON response")["type"],
                "written"
            );
            socket.close(None).await.expect("close owner socket");
            let (mut socket, _) = connect_async(socket_url(&member))
                .await
                .expect("member socket");
            for (request, expected) in [
                (
                    json!({"type":"read", "path":"data"}),
                    json!({"type":"read", "content":[42]}),
                ),
                (
                    json!({"type":"write", "path":"data", "content":[0]}),
                    json!({"type":"error", "code":"operationFailed"}),
                ),
            ] {
                socket
                    .send(Message::Text(request.to_string().into()))
                    .await
                    .expect("member request");
                let response = socket
                    .next()
                    .await
                    .expect("member response")
                    .expect("member frame");
                assert_eq!(
                    serde_json::from_str::<Value>(response.to_text().expect("JSON frame"))
                        .expect("JSON response"),
                    expected
                );
            }
            let residency = format!("{path}/residency");
            assert_eq!(
                call(&app, "GET", &residency, &member, Value::Null).await,
                (StatusCode::OK, json!({"mode":"full"}))
            );
            assert_eq!(
                call(
                    &app,
                    "PUT",
                    &residency,
                    &member,
                    json!({"mode":"passthrough"})
                )
                .await
                .0,
                StatusCode::FORBIDDEN
            );
            let download =
                format!("ws://{addr}{path}/sync?access_token={member}&mode=download&path=data");
            let (mut download, _) = connect_async(download)
                .await
                .expect("read-only member download");
            download.close(None).await.expect("close download");
            let metadata =
                |token| format!("ws://{addr}{path}/sync?access_token={token}&mode=metadata");
            for (token, url, status) in [
                (&member, metadata(&member), StatusCode::FORBIDDEN),
                (&stranger, metadata(&stranger), StatusCode::NOT_FOUND),
                (&stranger, socket_url(&stranger), StatusCode::UNAUTHORIZED),
            ] {
                assert!(
                    matches!(connect_async(url).await, Err(WebSocketError::Http(response)) if response.status() == status),
                    "{token}: expected {status}"
                );
            }
            assert_eq!(
                call(
                    &app,
                    "PUT",
                    &grant,
                    &owner,
                    json!({"memberSubject":"member","role":"read-write","wrappedKey":"AP8="})
                )
                .await
                .0,
                StatusCode::NO_CONTENT
            );
            for (actor, expected) in [
                (&member, StatusCode::FORBIDDEN),
                (&owner, StatusCode::NO_CONTENT),
            ] {
                assert_eq!(
                    call(&app, "PUT", &residency, actor, json!({"mode":"full"}))
                        .await
                        .0,
                    expected
                );
            }
            let (mut metadata_socket, _) = connect_async(metadata(&member))
                .await
                .expect("read-write member metadata socket");
            let config = ofdb_kv::SyncConfig::default();
            let hello = encode_frame(
                &KvMessage::Selection {
                    all: true,
                    limits: config,
                },
                config,
            )
            .expect("encode selection");
            metadata_socket
                .send(Message::Binary(hello.to_vec().into()))
                .await
                .expect("send metadata hello");
            assert_eq!(
                metadata_socket
                    .next()
                    .await
                    .expect("metadata response")
                    .expect("metadata frame")
                    .into_data(),
                hello.as_slice()
            );
            assert_eq!(
                call(
                    &app,
                    "DELETE",
                    &format!("{grant}/members/member"),
                    &owner,
                    Value::Null
                )
                .await
                .0,
                StatusCode::NO_CONTENT
            );
            socket
                .send(Message::Text(
                    json!({"type":"read", "path":"data"}).to_string().into(),
                ))
                .await
                .expect("read after revocation");
            let next = timeout(Duration::from_secs(5), socket.next())
                .await
                .expect("revoked session must stop");
            metadata_socket
                .send(Message::Binary(
                    encode_frame(
                        &KvMessage::Manifest {
                            entries: Vec::new(),
                            more: false,
                        },
                        config,
                    )
                    .expect("encode manifest")
                    .into(),
                ))
                .await
                .expect("metadata frame after revocation");
            let metadata_next = timeout(Duration::from_secs(5), metadata_socket.next())
                .await
                .expect("revoked metadata session must stop");
            assert!(!matches!(metadata_next, Some(Ok(Message::Binary(_)))));
            assert!(!matches!(next, Some(Ok(Message::Text(_)))));
        }
    }
    server.abort();
    let _ = server.await;
    drop(app);
    fs::remove_dir_all(root).expect("remove test root");
}
