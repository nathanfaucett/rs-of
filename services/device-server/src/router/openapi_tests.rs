#![allow(
    clippy::absolute_paths,
    reason = "test code uses fully qualified paths"
)]
use std::sync::Arc;

use axum::{body::Body, http::Request};
use data_node::{NodeGroup, NodeGroupClient};
use db::Service;
use device_service::HostedControlPlane;
use iroh::SecretKey;
use management_service::LocalPermissions;
use of_model::id::Id;
use serde_json::Value;
use tower::ServiceExt;

#[tokio::test]
async fn served_contract_matches_the_export() {
    let root = std::env::temp_dir().join(format!("device-openapi-{}", Id::now_v7()));
    std::fs::create_dir_all(&root).expect("create isolated schema directory");
    let engine = ofdb_sql::Database::open(root.join("identity.redb")).expect("identity database");
    let nodes = NodeGroup::create(&root.join("node"), SecretKey::generate(), "Server")
        .await
        .expect("Node group");
    let response = crate::build_router(
        crate::Permissions::Local(LocalPermissions::new(engine.client())),
        NodeGroupClient::local(Service::Device, nodes).expect("Device service"),
        "https://device.example/device",
        "/device",
        "storage-api",
        Arc::new(
            HostedControlPlane::new_with_issuer("http://127.0.0.1", "https://installation.example")
                .expect("construct unused control plane"),
        ),
    )
    .oneshot(
        Request::builder()
            .uri("/device/openapi.json")
            .body(Body::empty())
            .expect("public OpenAPI request"),
    )
    .await
    .expect("serve composed Device OpenAPI");
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("read composed Device OpenAPI");
    let document: Value = serde_json::from_slice(&body).expect("public Device OpenAPI JSON");
    let mut expected: Value = serde_json::from_str(include_str!("../../../../openapi/device.json"))
        .expect("exported Device contract");
    expected["servers"] = serde_json::json!([{ "url": "https://device.example/device" }]);
    assert_eq!(document, expected, "runtime Device contract matches export");

    let mut operations = document["paths"]
        .as_object()
        .expect("Device paths")
        .iter()
        .filter(|(path, _)| path.starts_with("/devices"))
        .flat_map(|(path, item)| {
            item.as_object()
                .expect("path item")
                .keys()
                .map(move |method| format!("{method} {path}"))
        })
        .collect::<Vec<_>>();
    operations.sort();
    assert_eq!(
        operations,
        [
            "delete /devices/{id}",
            "get /devices",
            "patch /devices/{id}",
            "post /devices",
            "post /devices/{id}/confirm",
            "put /devices/{id}/rule",
        ]
    );
    std::fs::remove_dir_all(root).expect("remove isolated schema directory");
}
