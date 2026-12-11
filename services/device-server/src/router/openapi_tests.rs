#![allow(
    clippy::absolute_paths,
    reason = "test code uses fully qualified paths"
)]
use std::sync::Arc;

use axum::{body::Body, http::Request};
use device_service::HostedControlPlane;

use management_service::ManagementService;
use management_service::ofdb::DbPermissionRepo;
use management_service::ofdb::DbRoleRepo;
use of_model::id::Id;
use serde_json::Value;
use tower::ServiceExt;

use crate::router::state::RouterState;

use crate::router::openapi_router::openapi_router;

#[tokio::test]
async fn composed_openapi_exposes_installation_device_lifecycle_without_selection() {
    assert_contract(&document().await);
}

async fn document() -> Value {
    let root = std::env::temp_dir().join(format!("device-openapi-{}", Id::now_v7()));
    std::fs::create_dir_all(&root).expect("create isolated schema export directory");
    let engine = Arc::new(
        ofdb_sql::Database::open(root.join("devices.redb")).expect("open isolated engine"),
    );
    let state = RouterState::new(
        "https://device.example/device",
        Arc::new(ManagementService::new(
            DbPermissionRepo::new(engine.client()),
            DbRoleRepo::new(engine.client()),
        )),
        Arc::new(
            HostedControlPlane::new_with_services(
                "http://127.0.0.1",
                "http://127.0.0.1",
                "https://installation.example",
            )
            .expect("construct unused control plane"),
        ),
        "storage-api",
    );
    let response = openapi_router(state, "/device")
        .split_for_parts()
        .0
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
    drop(engine);
    std::fs::remove_dir_all(root).expect("remove isolated schema export database");
    document
}

fn assert_contract(document: &Value) {
    let paths = document["paths"]
        .as_object()
        .expect("complete Device paths");
    let operations = paths
        .values()
        .flat_map(|item| item.as_object().expect("path item").values())
        .filter(|operation| operation.get("operationId").is_some())
        .count();
    assert_eq!(operations, 29, "complete Device operation inventory");
    assert!(paths.contains_key("/openapi.json"));
    for (path, method) in [
        ("/device", "get"),
        ("/devices", "get"),
        ("/devices/endpoints", "get"),
        ("/devices/endpoints/{endpoint_id}", "get"),
        ("/devices/identities/{device_id}", "get"),
        ("/devices/trusted", "get"),
        ("/devices/enrollments", "post"),
        ("/devices/revoke-self", "post"),
        ("/devices/pairings", "post"),
        ("/devices/pairings", "put"),
        ("/devices/pairings/{device_id}/payload", "get"),
        ("/devices/pairings/{device_id}/approve", "post"),
        ("/devices/{id}", "patch"),
        ("/devices/{id}", "delete"),
        ("/devices/{device_id}/restriction", "get"),
        ("/devices/{device_id}/restriction", "put"),
    ] {
        assert!(
            document["paths"][path][method].is_object(),
            "Device owns {method} {path}"
        );
    }
    assert!(paths.keys().all(|path| !path.starts_with("/device/")));
    assert_eq!(
        document["servers"][0]["url"],
        "https://device.example/device"
    );

    for path in [
        "/devices/{device_id}/owner",
        "/devices/{device_id}/selection",
        "/devices/{device_id}/selection/{application_id}/{kind}/{resource_id}",
        "/replication/admission",
        "/replication/devices/{endpoint_id}/selections",
        "/replication/owner-cleanup",
        "/replication/selection-snapshots/{endpoint_id}",
        "/replication/selection-snapshots/{endpoint_id}/admission",
    ] {
        assert!(!paths.contains_key(path), "obsolete route {path}");
    }
    let schemas = document["components"]["schemas"]
        .as_object()
        .expect("Device schemas");
    for schema in [
        "DeviceTransferRequest",
        "OwnerCopyCleanup",
        "SelectedResource",
        "SelectedResourcesResponse",
        "SelectionRequest",
        "ResourceKind",
    ] {
        assert!(!schemas.contains_key(schema), "obsolete schema {schema}");
    }
    let identity = &document["components"]["schemas"]["DeviceEndpointIdentity"];
    assert_eq!(
        identity["properties"]
            .as_object()
            .expect("Device identity properties")
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["adminAllowed", "deviceId", "endpointId"]
    );
    assert_eq!(
        identity["required"],
        serde_json::json!(["deviceId", "endpointId", "adminAllowed"])
    );
    for schema in ["DeviceInfo", "DeviceEnrollment", "TrustedDevice"] {
        let properties = document["components"]["schemas"][schema]["properties"]
            .as_object()
            .unwrap_or_else(|| panic!("{schema} properties"));
        assert!(
            !properties.contains_key("ownerSubject"),
            "{schema} must not expose User ownership"
        );
    }
}
