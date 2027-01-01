use std::{env, fs, sync::Arc};

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use data_node::NodeGroup;
use iroh::SecretKey;
use of_model::id::Id;
use ofdb_sql::Database;
use tower::ServiceExt;

#[tokio::test]
async fn local_constructor_serves_without_setup_or_schema_changes() {
    let root = env::temp_dir().join(format!("device-local-{}", Id::now_v7()));
    let identity = Database::in_memory();
    let nodes = NodeGroup::create(&root, SecretKey::generate(), "Server")
        .await
        .expect("Node group");
    let router = device_server::build_local_router(
        identity.client(),
        Arc::clone(&nodes),
        "http://127.0.0.1:1355/idp",
        None,
    )
    .expect("local constructor");
    let response = router
        .oneshot(
            Request::builder()
                .uri("/device/health")
                .body(Body::empty())
                .expect("health request"),
        )
        .await
        .expect("health response");
    assert_eq!(response.status(), StatusCode::OK);
    identity
        .client()
        .execute_sql("SELECT * FROM users LIMIT 0", None)
        .await
        .expect_err("Device must not initialize Identity schema");
    nodes.server().close().await;
    fs::remove_dir_all(root).expect("remove Node data");
}
