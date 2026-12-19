#![allow(
    clippy::missing_errors_doc,
    reason = "errors are propagated via Result"
)]
#![allow(
    clippy::absolute_paths,
    reason = "fully qualified paths in runtime setup"
)]
use std::sync::Arc;

use axum::Router;
use db::local_database;
use device_service::HostedControlPlane;
use device_service::ofdb::DbDeviceRepo;
use management_service::ManagementService;
use management_service::ofdb::DbPermissionRepo;
use management_service::ofdb::DbRoleRepo;
use ofdb_sql::Client;
use ofdb_sql::Database as SqlDatabase;

use crate::{
    AppConfig,
    database_client::{device_client, identity_client},
    router::{openapi_router::openapi_router, state::RouterState},
};

#[allow(dead_code, reason = "reserved for future database configuration")]
type DbPermission = DbPermissionRepo;
#[allow(dead_code, reason = "reserved for future database configuration")]
type DbRole = DbRoleRepo;

/// Builds the local Device API without setup or admission.
pub async fn build_local_router(
    data_dir: &std::path::Path,
    _port: u16,
    idp_base: &str,
    db: Option<Arc<SqlDatabase>>,
    http_client: Option<reqwest::Client>,
) -> std::io::Result<Router> {
    let database = local_database(data_dir, db).await?;
    device_service::ofdb::up(&database.database)
        .await
        .map_err(std::io::Error::other)?;
    let client = database.client();
    let storage_base = format!("{}/storage", idp_base.trim_end_matches("/idp"));
    let control = HostedControlPlane::new_with_issuer(idp_base, idp_base)
        .and_then(|control| {
            control.with_idp_service_client(
                "01a22309-c40d-71b5-b1b5-1f76efc88f46",
                "local-password",
                idp_base,
            )
        })
        .map_err(std::io::Error::other)?;
    let control = match http_client {
        Some(client) => control.with_http_client(client),
        None => control,
    };
    build_router(
        client.clone(),
        client,
        &format!("{}/device", idp_base.trim_end_matches("/idp")),
        "/device",
        &storage_base,
        Arc::new(control),
    )
    .await
    .map_err(std::io::Error::other)
}

/// Builds the serving router from the configured identity and Device clients.
///
/// # Errors
/// Returns an error when either configured owner is unavailable or rejects its schema.
pub async fn build_configured_router(
    config: &AppConfig,
    control_plane: Arc<HostedControlPlane>,
) -> std::io::Result<Router> {
    let (identity, devices) = tokio::try_join!(identity_client(config), device_client(config))?;
    build_router(
        identity,
        devices,
        &config.api_public_uri,
        config.server.prefix(),
        &config.storage_audience,
        control_plane,
    )
    .await
    .map_err(std::io::Error::other)
}

/// Composes serving from an initialized Device database.
pub async fn build_router(
    identity: Client,
    devices: Client,
    api_base_uri: &str,
    prefix: &str,
    storage_audience: &str,
    control_plane: Arc<HostedControlPlane>,
) -> Result<Router, ofdb_sql::QueryError> {
    let control_plane = Arc::new(
        control_plane
            .as_ref()
            .clone()
            .with_local_devices(Arc::new(DbDeviceRepo::new(devices))),
    );
    let management_service = Arc::new(ManagementService::new(
        DbPermissionRepo::new(identity.clone()),
        DbRoleRepo::new(identity),
    ));
    let router_state = RouterState::new(
        api_base_uri,
        management_service,
        control_plane,
        storage_audience,
    );

    Ok(openapi_router(router_state, prefix).into())
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use ofdb_sql::Database;
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn configured_router_uses_selected_identity_and_device_stores() {
        let root =
            std::env::temp_dir().join(format!("device-configured-{}", of_model::id::Id::now_v7()));
        fs::create_dir(&root).expect("test root");
        let identity_path = root.join("identity.redb");
        let identity_engine = Database::open(&identity_path).expect("identity database");
        idp_service::ofdb::up(&identity_engine.client())
            .await
            .expect("identity schema");
        management_service::ofdb::up(&identity_engine.client())
            .await
            .expect("management schema");
        drop(identity_engine);

        let data_dir = root.join("device");
        let config = AppConfig {
            data_dir: data_dir.to_string_lossy().into_owned(),
            identity_database_path: Some(identity_path.to_string_lossy().into_owned()),
            api_public_uri: "http://127.0.0.1:3003".into(),
            idp_api_base: "http://127.0.0.1:3000".into(),
            storage_api_base: "http://127.0.0.1:3002".into(),
            expected_issuer: "http://127.0.0.1:3000".into(),
            storage_audience: "http://127.0.0.1:3002".into(),
            ..AppConfig::default()
        };
        let control = HostedControlPlane::new_with_services(
            &config.idp_api_base,
            &config.storage_api_base,
            &config.expected_issuer,
        )
        .expect("control plane");
        let router = Box::pin(build_configured_router(&config, Arc::new(control)))
            .await
            .expect("configured router");
        let response = router
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .expect("health request"),
            )
            .await
            .expect("health response");

        assert_eq!(response.status(), StatusCode::OK);
        assert!(data_dir.join("devices.redb").is_file());
        assert!(PathBuf::from(&root).join("identity.redb").is_file());
        assert!(!root.join("unified.redb").exists());
        fs::remove_dir_all(&root).expect("clean test root");
    }
}
