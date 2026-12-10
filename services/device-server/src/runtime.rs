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

use crate::router::{openapi_router::openapi_router, state::RouterState};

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
    let control = HostedControlPlane::new_with_services(idp_base, &storage_base, idp_base)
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
