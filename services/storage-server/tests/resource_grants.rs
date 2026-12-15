#![cfg(feature = "network")]

use std::{env, fs, sync::Arc};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use db::adapters::EmbeddedDatabase;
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
use serde_json::{Value, json};
use storage_server::{IdpClient, RouterState, resource_router};
use storage_service::{ResourceOwner, database_runtime::DatabaseRuntime};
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
    let revoke = format!("{resource}/members/alice");
    let no_body = Value::Null;
    let grant = |member, role| json!({"memberSubject": member, "role": role, "wrappedKey": "AP8="});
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
        call(
            &app,
            "PUT",
            &claim,
            "alice-reader",
            json!({"wrappedKey":"AQI="})
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, "PUT", &claim, "alice", json!({"wrappedKey":"?"}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(&app, "PUT", &claim, "alice", json!({"wrappedKey":"AQI="}))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let (status, own) = call(&app, "GET", all, "alice", no_body.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        own,
        json!([{"ownerSubject":"owner", "resourceId":db.id, "memberSubject":"alice", "role":"read-only", "wrappedKey":"AQI=", "claimed":true}])
    );
    assert_eq!(
        call(&app, "GET", all, "bob", no_body.clone()).await.1[0]["wrappedKey"],
        "AP8="
    );
    assert_eq!(
        call(&app, "DELETE", &revoke, "owner", no_body.clone())
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(call(&app, "GET", all, "alice", no_body).await.1, json!([]));
    assert_eq!(
        call(&app, "PUT", &claim, "alice", json!({"wrappedKey":"AQI="}))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    drop(app);
    drop(embedded);
    fs::remove_dir_all(root).expect("remove test root");
}
