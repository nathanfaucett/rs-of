#![allow(
    clippy::absolute_paths,
    reason = "test code uses fully qualified paths"
)]
#![allow(
    clippy::needless_pass_by_value,
    reason = "test helper function signature"
)]
#![allow(clippy::too_many_lines, reason = "comprehensive integration test")]
use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
};
use device_service::DeviceRepo;
use device_service::HostedControlPlane;
use device_service::ofdb::DbDeviceRepo;
use iroh::SecretKey;
use management_service::ManagementService;
use management_service::ofdb::DbPermissionRepo;
use management_service::ofdb::DbRoleRepo;
use of_model::id::Id;
use of_model::idp::contract::error_code::ErrorCode;
use of_model::idp::contract::permission_evaluation::IdentityAction;

use crate::router::{middleware::device_authorization::DeviceAuthorization, state::RouterState};

async fn up(engine: &ofdb_sql::Database) -> Result<(), ofdb_sql::QueryError> {
    management_service::ofdb::up(&engine.client()).await?;
    device_service::ofdb::up(engine).await
}

fn state(engine: Arc<ofdb_sql::Database>) -> RouterState {
    RouterState::new(
        "http://127.0.0.1",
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
            .expect("construct control plane"),
        ),
        "storage-api",
    )
}

#[tokio::test]
async fn restriction_api_updates_installation_device_with_separate_management_grants() {
    use crate::router::routes::device_restriction::get_device_restriction;
    use crate::router::routes::device_restriction::put_device_restriction;
    use of_model::server::device::device_restriction::DeviceRestriction;

    let root = std::env::temp_dir().join(format!("restriction-api-{}.redb", Id::now_v7()));
    let engine = Arc::new(ofdb_sql::Database::open(&root).expect("open Device database"));
    up(&engine).await.expect("initialize Device schema");
    let mut state = state(Arc::clone(&engine));
    let administrator = Id::now_v7();
    let devices = Arc::new(DbDeviceRepo::new(engine.client()));
    let device = devices
        .create(
            "test".into(),
            SecretKey::generate().public().to_string(),
            "address".into(),
            Vec::new(),
            0,
        )
        .await
        .expect("first approved Installation Device");
    let owner_api = axum::Router::new()
        .route(
            "/oauth2/token",
            axum::routing::post(|| async {
                Json(serde_json::json!({
                    "access_token":"lookup-token", "token_type":"Bearer", "expires_in":300,
                    "scope":"idp.token.validate idp.user.lookup", "iss":"https://installation.example"
                }))
            }),
        )
        .route(
            "/users/{user}/active",
            axum::routing::get(move |Path(user): Path<Id>| async move {
                if user == administrator {
                    axum::http::StatusCode::NO_CONTENT
                } else {
                    axum::http::StatusCode::NOT_FOUND
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind IdP fixture");
    let address = listener.local_addr().expect("address");
    let server = tokio::spawn(async move {
        axum::serve(listener, owner_api)
            .await
            .expect("serve IdP fixture");
    });
    let url = format!("http://{address}");
    state.control_plane = Arc::new(
        HostedControlPlane::new_with_services(&url, &url, "https://installation.example")
            .expect("control plane")
            .with_idp_service_client("lookup", "secret", "idp-services")
            .expect("scoped IdP lookup")
            .with_local_devices(Arc::clone(&devices)),
    );
    let role = state
        .management_service
        .create_role(Id::nil(), "restriction-admin", None)
        .await
        .expect("role");
    let update = state
        .management_service
        .create_permission(
            Id::nil(),
            IdentityAction::DeviceRestrictionsUpdate.permission(),
            None,
        )
        .await
        .expect("update action");
    state
        .management_service
        .add_permission_to_role(Id::nil(), role.id, update.id)
        .await
        .expect("grant update");
    state
        .management_service
        .add_role_to_user(Id::nil(), administrator, role.id)
        .await
        .expect("grant administrator");
    let actor = || DeviceAuthorization::new(administrator, Id::now_v7());
    assert!(
        get_device_restriction(State(state.clone()), Path(device.id), actor())
            .await
            .is_err(),
        "update does not grant read"
    );
    put_device_restriction(
        State(state.clone()),
        Path(device.id),
        actor(),
        Json(DeviceRestriction {
            admin_allowed: false,
        }),
    )
    .await
    .expect("authorized Installation Device update");
    let read = state
        .management_service
        .create_permission(
            Id::nil(),
            IdentityAction::DeviceRestrictionsRead.permission(),
            None,
        )
        .await
        .expect("read action");
    state
        .management_service
        .add_permission_to_role(Id::nil(), role.id, read.id)
        .await
        .expect("grant read");
    assert!(
        !get_device_restriction(State(state.clone()), Path(device.id), actor())
            .await
            .expect("read current restriction")
            .0
            .admin_allowed
    );
    assert!(
        put_device_restriction(
            State(state.clone()),
            Path(Id::now_v7()),
            actor(),
            Json(DeviceRestriction {
                admin_allowed: true,
            }),
        )
        .await
        .is_err(),
        "unknown Device target rejected"
    );
    assert!(
        !devices
            .get(device.id)
            .await
            .expect("read Device config")
            .expect("Device")
            .admin_allowed
    );
    server.abort();
    let _ = server.await;
    drop(state);
    drop(engine);
    std::fs::remove_file(root).expect("remove fixture");
}

#[tokio::test]
async fn restriction_api_denies_without_installation_grant_and_preserves_device_config() {
    use of_model::server::device::device_restriction::DeviceRestriction;

    let root = std::env::temp_dir().join(format!("restriction-policy-{}.redb", Id::now_v7()));
    let engine = Arc::new(ofdb_sql::Database::open(&root).expect("open Device database"));
    up(&engine).await.expect("initialize Device schema");
    let state = state(Arc::clone(&engine));
    let devices = DbDeviceRepo::new(engine.client());
    let device = devices
        .create(
            "test".into(),
            SecretKey::generate().public().to_string(),
            "address".into(),
            Vec::new(),
            0,
        )
        .await
        .expect("first approved Installation Device");
    devices
        .set_admin_allowed(device.id, false)
        .await
        .expect("set retained Device restriction");
    let result = crate::router::routes::device_restriction::put_device_restriction(
        State(state.clone()),
        Path(device.id),
        DeviceAuthorization::new(Id::now_v7(), Id::now_v7()),
        Json(DeviceRestriction {
            admin_allowed: true,
        }),
    )
    .await;
    assert_eq!(
        result.expect_err("requires Installation grant").error,
        ErrorCode::AccessDenied
    );
    assert!(
        !devices
            .get(device.id)
            .await
            .expect("read Device config")
            .expect("Device")
            .admin_allowed
    );
    drop(state);
    drop(engine);
    std::fs::remove_file(root).expect("remove fixture");
}
