#![cfg(feature = "network")]
#![allow(
    clippy::absolute_paths,
    reason = "Test code uses std and external crates directly"
)]

use std::{collections::HashMap, env, fs, sync::Arc};

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, State},
    http::Request,
    routing::get,
    routing::post,
};
use db::adapters::EmbeddedDatabase;
use management_service::{
    ManagementService,
    ofdb::{DbPermissionRepo, DbRoleRepo, provision_initial_operator, up},
};
use of_model::{
    contract::{
        principal_type::PrincipalType, standard_claims::StandardClaims, token_type::TokenType,
        token_use::TokenUse,
    },
    id::Id,
    idp::contract::{
        introspection_response::IntrospectionResponse,
        permission_evaluation::MANAGEMENT_APPLICATION_URI,
    },
    storage::namespace::StorageNamespace,
};
use serde_json::{Value, json};
use storage_server::{DeviceClient, IdpClient, RouterState, resource_router};
use storage_service::{
    database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tower::ServiceExt;

#[derive(Clone)]
struct Namespace {
    user: String,
    application: Id,
}

impl StorageNamespace for Namespace {
    fn user_sub(&self) -> &str {
        &self.user
    }

    fn application_id(&self) -> Id {
        self.application
    }
}

fn identity(user: Id, application: Id) -> IntrospectionResponse {
    IntrospectionResponse {
        claims: StandardClaims {
            r#type: TokenType::Bearer,
            r#use: TokenUse::Access,
            exp: i64::MAX,
            iat: 0,
            nbf: 0,
            iss: "https://idp.example".into(),
            aud: MANAGEMENT_APPLICATION_URI.into(),
            client_id: "management-browser".into(),
            sub: user.to_string(),
            principal_type: PrincipalType::User,
            resource: None,
            authorization_details: None,
            scope: vec![],
        },
        application_id: application.to_string(),
    }
}

async fn issue_device_token() -> Json<Value> {
    Json(json!({
        "access_token": "device-token",
        "token_type": "Bearer",
        "expires_in": 300,
        "scope": "management.device.list management.device.lookup",
        "iss": "https://idp.example"
    }))
}

async fn approved_device(
    State((restricted_device, endpoint)): State<(Id, String)>,
    Path(device_id): Path<String>,
) -> Json<Value> {
    Json(json!({
        "deviceId": device_id,
        // A Device keeps its endpoint key between lookups.
        "endpointId": endpoint,
        "adminAllowed": device_id != restricted_device.to_string()
    }))
}

async fn put_selection(app: &Router, token: &str, selection: &Value) -> axum::http::StatusCode {
    app.clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/storage/selections")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(selection.to_string()))
                .expect("create Selection request"),
        )
        .await
        .expect("create Selection response")
        .status()
}

async fn list_selection_status(
    app: &Router,
    token: &str,
    device_id: Id,
    user_id: Id,
    application_id: Id,
) -> axum::http::StatusCode {
    app.clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/storage/selections?deviceId={device_id}&userId={user_id}&applicationId={application_id}"
                ))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .expect("list Selection request"),
        )
        .await
        .expect("list Selection response")
        .status()
}

async fn delete_selection(
    app: &Router,
    token: &str,
    device_id: Id,
    user_id: Id,
    application_id: Id,
    resource_kind: &str,
    resource_id: Id,
) -> axum::http::StatusCode {
    app.clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!(
                    "/storage/selections/{device_id}/{user_id}/{application_id}/{resource_kind}/{resource_id}"
                ))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .expect("delete Selection request"),
        )
        .await
        .expect("delete Selection response")
        .status()
}

async fn get_selections(
    app: &Router,
    token: &str,
    device_id: Id,
    user_id: Id,
    application_id: Id,
) -> Value {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/storage/selections?deviceId={device_id}&userId={user_id}&applicationId={application_id}"
                ))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .expect("list Selection request"),
        )
        .await
        .expect("list Selection response");
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), 4096)
            .await
            .expect("Selection response body"),
    )
    .expect("Selection response JSON")
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "the acceptance covers CRUD authorization across the public Storage API"
)]
async fn storage_selection_crud_is_exact_and_does_not_delete_the_resource() {
    let root = env::temp_dir().join(format!("storage-selection-{}", Id::now_v7()));
    let embedded = EmbeddedDatabase::open(&root)
        .await
        .expect("Management database");
    let client = embedded.database.client();
    up(&client).await.expect("Management policy schema");

    let owner = Id::now_v7();
    let management_application = Id::now_v7();
    let application = Id::now_v7();
    let other_application = Id::now_v7();
    let device_id = Id::now_v7();
    let restricted_device_id = Id::now_v7();
    let other_user = Id::now_v7();
    let denied_user = Id::now_v7();
    provision_initial_operator(&client, owner, management_application)
        .await
        .expect("Management administrator policy");
    let management = ManagementService::new(
        DbPermissionRepo::new(client.clone()),
        DbRoleRepo::new(client.clone()),
    );

    let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Device mock listener");
    let mock_address = mock_listener.local_addr().expect("Device mock address");
    let mock_base = format!("http://{mock_address}");
    let mock_router = Router::new()
        .route("/idp/oauth2/token", post(issue_device_token))
        .route(
            "/device/devices/identities/{device_id}",
            get(approved_device),
        )
        .with_state((
            restricted_device_id,
            iroh::SecretKey::generate().public().to_string(),
        ));
    let mock_server = tokio::spawn(async move {
        axum::serve(mock_listener, mock_router)
            .await
            .expect("serve Device mock");
    });
    let device_client = DeviceClient::new(
        &format!("{mock_base}/device"),
        &format!("{mock_base}/idp"),
        "storage-service",
        "test-secret",
        "https://idp.example",
        MANAGEMENT_APPLICATION_URI,
    )
    .expect("Storage Device client");

    let identities = HashMap::from([
        (
            "management".to_owned(),
            identity(owner, management_application),
        ),
        (
            "denied".to_owned(),
            identity(denied_user, management_application),
        ),
    ]);
    let idp = IdpClient::local(move |token| {
        let result = identities
            .get(&token)
            .cloned()
            .ok_or(storage_server::IdpIntrospectionError::InvalidToken);
        async move { result }
    });
    let endpoint = iroh::SecretKey::generate().public();
    let state = RouterState::new("https://storage.example", endpoint.to_string())
        .with_idp_client(idp)
        .with_device_client(device_client)
        .with_management_policy(management, management_application);
    let replica_root = root.join("replicas");
    fs::create_dir_all(&replica_root).expect("Replica root");
    let databases = Arc::new(
        DatabaseRuntime::new(&root.join("storage"), &replica_root).expect("Storage runtime"),
    );
    let file_systems = Arc::new(
        ScopedFileSystemRuntime::new(root.join("filesystems"), &replica_root, endpoint)
            .expect("filesystem runtime"),
    );
    let namespace = Namespace {
        user: owner.to_string(),
        application,
    };
    let (resource, _) = databases
        .create(&namespace, Some("Selected SQL".into()))
        .expect("first User SQL Resource");
    let other_namespace = Namespace {
        user: other_user.to_string(),
        application,
    };
    let (other_resource, _) = databases
        .create(&other_namespace, Some("Other User SQL Resource".into()))
        .expect("second User SQL Resource");
    let kv_namespace = Namespace {
        user: owner.to_string(),
        application: other_application,
    };
    let (kv_resource, _) = databases
        .create_kv(&kv_namespace, Some("Selected KV".into()))
        .expect("KV Resource in another Application");
    let (other_app_resource, _) = databases
        .create(&kv_namespace, Some("Other Application SQL".into()))
        .expect("SQL Resource in another Application");
    let filesystem_resource = file_systems
        .create_resource(&namespace, Some("Selected filesystem".into()))
        .await
        .expect("filesystem in first namespace");
    let other_user_filesystem = file_systems
        .create_resource(&other_namespace, Some("Other User filesystem".into()))
        .await
        .expect("filesystem in second User namespace");
    let other_application_filesystem = file_systems
        .create_resource(&kv_namespace, Some("Other Application filesystem".into()))
        .await
        .expect("filesystem in another Application namespace");

    let app = resource_router(
        state,
        Some(Arc::clone(&databases)),
        Some(Arc::clone(&file_systems)),
    );
    let selection = json!({
        "deviceId": device_id,
        "userId": owner,
        "applicationId": application,
        "resourceKind": "sql",
        "resourceId": resource.id,
    });
    let other_selection = json!({
        "deviceId": device_id,
        "userId": other_user,
        "applicationId": application,
        "resourceKind": "sql",
        "resourceId": other_resource.id,
    });
    let kv_selection = json!({
        "deviceId": device_id,
        "userId": owner,
        "applicationId": other_application,
        "resourceKind": "kv",
        "resourceId": kv_resource.id,
    });
    let other_app_selection = json!({
        "deviceId": device_id,
        "userId": owner,
        "applicationId": other_application,
        "resourceKind": "sql",
        "resourceId": other_app_resource.id,
    });
    let filesystem_selection = json!({
        "deviceId": device_id,
        "userId": owner,
        "applicationId": application,
        "resourceKind": "filesystem",
        "resourceId": filesystem_resource.id.as_uuid(),
    });
    let other_user_filesystem_selection = json!({
        "deviceId": device_id,
        "userId": other_user,
        "applicationId": application,
        "resourceKind": "filesystem",
        "resourceId": other_user_filesystem.id.as_uuid(),
    });
    let other_application_filesystem_selection = json!({
        "deviceId": device_id,
        "userId": owner,
        "applicationId": other_application,
        "resourceKind": "filesystem",
        "resourceId": other_application_filesystem.id.as_uuid(),
    });

    assert_eq!(
        put_selection(&app, "denied", &selection).await,
        axum::http::StatusCode::FORBIDDEN,
        "Management permission is checked independently"
    );
    let restricted_selection = json!({
        "deviceId": restricted_device_id,
        "userId": owner,
        "applicationId": application,
        "resourceKind": "sql",
        "resourceId": resource.id,
    });
    assert_eq!(
        put_selection(&app, "management", &restricted_selection).await,
        axum::http::StatusCode::FORBIDDEN,
        "Device restriction is checked independently"
    );
    let wrong_namespace = json!({
        "deviceId": device_id,
        "userId": owner,
        "applicationId": application,
        "resourceKind": "sql",
        "resourceId": other_resource.id,
    });
    assert_eq!(
        put_selection(&app, "management", &wrong_namespace).await,
        axum::http::StatusCode::NOT_FOUND,
        "Resource lookup uses the exact User/Application namespace"
    );
    let wrong_kind = json!({
        "deviceId": device_id,
        "userId": owner,
        "applicationId": application,
        "resourceKind": "kv",
        "resourceId": resource.id,
    });
    assert_eq!(
        put_selection(&app, "management", &wrong_kind).await,
        axum::http::StatusCode::NOT_FOUND,
        "Resource lookup uses the exact Resource kind"
    );
    let wrong_filesystem_namespace = json!({
        "deviceId": device_id,
        "userId": owner,
        "applicationId": application,
        "resourceKind": "filesystem",
        "resourceId": other_user_filesystem.id.as_uuid(),
    });
    assert_eq!(
        put_selection(&app, "management", &wrong_filesystem_namespace).await,
        axum::http::StatusCode::NOT_FOUND,
        "filesystem lookup uses the exact User/Application namespace"
    );

    assert_eq!(
        put_selection(&app, "management", &selection).await,
        axum::http::StatusCode::NO_CONTENT
    );
    assert_eq!(
        put_selection(&app, "management", &other_selection).await,
        axum::http::StatusCode::NO_CONTENT
    );
    assert_eq!(
        put_selection(&app, "management", &kv_selection).await,
        axum::http::StatusCode::NO_CONTENT,
        "Storage selects an exact KV Resource in another Application"
    );
    assert_eq!(
        put_selection(&app, "management", &other_app_selection).await,
        axum::http::StatusCode::NO_CONTENT,
        "Storage selects an exact SQL Resource in another Application"
    );
    assert_eq!(
        put_selection(&app, "management", &filesystem_selection).await,
        axum::http::StatusCode::NO_CONTENT,
        "Storage selects a filesystem Resource through the generic Selection contract"
    );
    assert_eq!(
        put_selection(&app, "management", &other_user_filesystem_selection).await,
        axum::http::StatusCode::NO_CONTENT
    );
    assert_eq!(
        put_selection(&app, "management", &other_application_filesystem_selection).await,
        axum::http::StatusCode::NO_CONTENT
    );
    assert_eq!(
        list_selection_status(&app, "denied", device_id, owner, application).await,
        axum::http::StatusCode::FORBIDDEN,
        "Management permission is checked for Selection reads"
    );
    assert_eq!(
        list_selection_status(&app, "management", restricted_device_id, owner, application).await,
        axum::http::StatusCode::FORBIDDEN,
        "Device configuration is checked for Selection reads"
    );
    assert_eq!(
        delete_selection(
            &app,
            "denied",
            device_id,
            owner,
            application,
            "sql",
            resource.id
        )
        .await,
        axum::http::StatusCode::FORBIDDEN,
        "Management permission is checked for Selection deletion"
    );
    assert_eq!(
        delete_selection(
            &app,
            "management",
            restricted_device_id,
            owner,
            application,
            "sql",
            resource.id,
        )
        .await,
        axum::http::StatusCode::FORBIDDEN,
        "Device configuration is checked for Selection deletion"
    );
    assert_eq!(
        delete_selection(
            &app,
            "management",
            device_id,
            owner,
            application,
            "sql",
            other_resource.id
        )
        .await,
        axum::http::StatusCode::NOT_FOUND,
        "Resource lookup uses the exact User/Application namespace for deletion"
    );
    assert_eq!(
        get_selections(&app, "management", device_id, owner, application).await["items"],
        json!([selection, filesystem_selection])
    );
    assert_eq!(
        get_selections(&app, "management", device_id, other_user, application).await["items"],
        json!([other_selection, other_user_filesystem_selection])
    );
    assert_eq!(
        get_selections(&app, "management", device_id, owner, other_application,).await["items"],
        json!([
            other_app_selection,
            kv_selection,
            other_application_filesystem_selection
        ])
    );

    let removed = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!(
                    "/storage/selections/{device_id}/{owner}/{application}/sql/{}",
                    resource.id
                ))
                .header("authorization", "Bearer management")
                .body(Body::empty())
                .expect("delete Selection request"),
        )
        .await
        .expect("delete Selection response");
    assert_eq!(removed.status(), axum::http::StatusCode::NO_CONTENT);
    assert_eq!(
        get_selections(&app, "management", device_id, owner, application).await["items"],
        json!([filesystem_selection])
    );
    assert_eq!(
        get_selections(&app, "management", device_id, other_user, application).await["items"],
        json!([other_selection, other_user_filesystem_selection])
    );
    assert_eq!(
        delete_selection(
            &app,
            "management",
            device_id,
            owner,
            application,
            "filesystem",
            filesystem_resource.id.as_uuid(),
        )
        .await,
        axum::http::StatusCode::NO_CONTENT,
        "filesystem deselection removes the exact User/Application/Resource tuple"
    );
    assert_eq!(
        get_selections(&app, "management", device_id, owner, application).await["items"],
        json!([])
    );
    assert_eq!(
        delete_selection(
            &app,
            "management",
            device_id,
            owner,
            other_application,
            "kv",
            kv_resource.id,
        )
        .await,
        axum::http::StatusCode::NO_CONTENT,
        "KV deselection removes only the exact typed Selection"
    );
    assert_eq!(
        get_selections(&app, "management", device_id, owner, other_application,).await["items"],
        json!([other_app_selection, other_application_filesystem_selection])
    );
    assert!(
        file_systems
            .list_resources(&namespace)
            .await
            .expect("filesystem catalog remains accessible after deselection")
            .iter()
            .any(|resource| resource.id == filesystem_resource.id),
        "filesystem deselection must not delete the logical Resource"
    );
    assert!(
        databases
            .get_kv(&kv_namespace, kv_resource.id)
            .expect("KV Resource remains accessible after deselection")
            .is_some()
    );
    assert!(
        databases
            .get(&namespace, resource.id)
            .expect("first Resource remains accessible")
            .is_some()
    );
    assert!(
        databases
            .get(&other_namespace, other_resource.id)
            .expect("second Resource remains accessible")
            .is_some()
    );

    mock_server.abort();
    drop(app);
    drop(embedded);
    fs::remove_dir_all(root).expect("remove test state");
}
