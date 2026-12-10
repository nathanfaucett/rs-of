#![allow(
    clippy::absolute_paths,
    reason = "test code uses fully qualified paths"
)]
#![allow(
    clippy::single_match_else,
    reason = "match for destructuring with error handling"
)]
#![allow(clippy::option_if_let_else, reason = "explicit if-else for clarity")]
use std::sync::Arc;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use ofdb_sql::Database as SqlDatabase;
use ofdb_sql::SharedHost;
use tower::ServiceExt;

#[tokio::test]
async fn local_constructor_accepts_shared_and_owner_databases_without_setup() {
    for injected in [true, false] {
        let root =
            std::env::temp_dir().join(format!("device-local-{}", of_model::id::Id::now_v7()));
        let (shared, client): (Option<Arc<SqlDatabase>>, Option<ofdb_sql::Client>) = if injected {
            let storage = SharedHost::in_memory().expect("in-memory storage");
            let database = SqlDatabase::open_shared(&storage, "control").expect("open shared");
            let client = database.client();
            (Some(Arc::new(database)), Some(client))
        } else {
            (None, None)
        };
        let router = device_server::build_local_router(
            &root,
            1355,
            "http://127.0.0.1:1355/idp",
            shared,
            None,
        )
        .await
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
        let client = match client {
            Some(client) => client,
            None => {
                let storage = SharedHost::create(root.join("unified.redb"))
                    .expect("reopen local Device host");
                SqlDatabase::open_shared(&storage, "control")
                    .expect("reopen local Device database")
                    .client()
            }
        };
        client
            .execute_sql("SELECT * FROM devices LIMIT 0", None)
            .await
            .expect("Device initializes its own schema");
        client
            .execute_sql("SELECT * FROM users LIMIT 0", None)
            .await
            .expect_err("Device must not initialize Identity schema");
        assert_eq!(root.join("unified.redb").exists(), !injected);
        assert!(!root.join("device.setup-host").exists());
        if root.exists() {
            std::fs::remove_dir_all(root).expect("remove owner data");
        }
    }
}
