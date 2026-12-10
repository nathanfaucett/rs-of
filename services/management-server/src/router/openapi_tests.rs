#![allow(
    clippy::absolute_paths,
    reason = "test code uses fully qualified paths"
)]
use axum::{body::Body, http::Request};
use std::sync::Arc;
use tower::ServiceExt;
#[tokio::test]
async fn management_serves_only_permission_contract() {
    let identity = Arc::new(ofdb_sql::Database::in_memory());
    let control = Arc::new(
        device_service::hosted_control_plane::HostedControlPlane::new("https://idp.example")
            .expect("control"),
    );
    let client = identity.client();
    let router = crate::runtime::build_router(
        client.clone(),
        "https://node.example",
        "/management",
        control,
    )
    .await
    .expect("router");
    client
        .execute_sql("SELECT * FROM roles LIMIT 0", None)
        .await
        .expect("Management initializes its own schema");
    client
        .execute_sql("SELECT * FROM devices LIMIT 0", None)
        .await
        .expect_err("Management must not initialize Device schema");
    for (method, path) in [
        (
            "GET",
            "/management/devices/01890f4e-7c00-7000-8000-000000000001/sync-selections",
        ),
        (
            "POST",
            "/management/devices/01890f4e-7c00-7000-8000-000000000001/sync-selections",
        ),
        (
            "GET",
            "/management/resources/01890f4e-7c00-7000-8000-000000000001/sync-targets",
        ),
    ] {
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(
            response.status(),
            http::StatusCode::NOT_FOUND,
            "{method} {path}"
        );
    }
    let response = router
        .oneshot(
            Request::get("/management/openapi.json")
                .body(Body::empty())
                .expect("request"),
        )
        .await
        .expect("response");
    assert_eq!(response.status(), http::StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body");
    let document: serde_json::Value = serde_json::from_slice(&body).expect("contract");
    assert!(
        document["paths"]
            .as_object()
            .expect("paths")
            .keys()
            .all(|path| !path.starts_with("/device")
                && !path.starts_with("/replication")
                && !path.starts_with("/resources"))
    );
}
