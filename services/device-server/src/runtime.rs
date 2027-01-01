#![allow(
    clippy::missing_errors_doc,
    reason = "errors are propagated via Result"
)]
#![allow(
    clippy::absolute_paths,
    reason = "fully qualified paths in runtime setup"
)]
#[cfg(feature = "cli")]
use std::path::Path;
use std::sync::Arc;

use axum::Router;
#[cfg(feature = "cli")]
use data_node::device_key;
use data_node::{NodeGroup, NodeGroupClient};
use db::Service;
use device_service::HostedControlPlane;
#[cfg(feature = "cli")]
use device_service::ManagementPermissionClient;
use management_service::LocalPermissions;
use ofdb_sql::Client;

use crate::router::{Permissions, openapi_router::openapi_router, state::RouterState};
#[cfg(feature = "cli")]
use crate::{AppConfig, database_client::identity_client, services_node::ServicesNode};

/// Builds the local Device API without setup or admission.
pub fn build_local_router(
    identity: Client,
    nodes: Arc<NodeGroup>,
    idp_base: &str,
    http_client: Option<reqwest::Client>,
) -> std::io::Result<Router> {
    let base = idp_base.trim_end_matches("/idp");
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
    Ok(build_router(
        Permissions::Local(LocalPermissions::new(identity)),
        NodeGroupClient::local(Service::Device, nodes)?,
        &format!("{base}/device"),
        "/device",
        &format!("{base}/storage"),
        Arc::new(control),
    ))
}

/// Builds the serving router from the configuration, and the Node of this service if the
/// services do not use a separate one.
///
/// # Errors
/// Returns an error when the configuration is incomplete, or the Node or the identity database is
/// unavailable.
#[cfg(feature = "cli")]
pub async fn build_configured_router(
    config: &AppConfig,
    control_plane: Arc<HostedControlPlane>,
) -> std::io::Result<(Router, Option<ServicesNode>)> {
    let (permissions, group, node) = match (&config.node, &config.management_permissions) {
        (Some(node), Some(management)) => (
            Permissions::Management(Arc::new(ManagementPermissionClient::new(
                management,
                Arc::<HostedControlPlane>::clone(&control_plane),
            )?)),
            NodeGroupClient::connect(node).await?,
            None,
        ),
        (None, None) => {
            let data_dir = Path::new(&config.data_dir);
            let permissions = LocalPermissions::new(identity_client(config).await?);
            let key = device_key(&data_dir.join("node"), true)?;
            let node = ServicesNode::open(data_dir, key, "Server").await?;
            (
                Permissions::Local(permissions),
                NodeGroupClient::local(Service::Device, Arc::clone(&node.group))?,
                Some(node),
            )
        }
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "set node and management_permissions together, because Management owns the policy",
            ));
        }
    };
    let router = build_router(
        permissions,
        group,
        &config.api_public_uri,
        config.server.prefix(),
        &config.storage_audience,
        control_plane,
    );
    Ok((router, node))
}

/// Composes serving from Management's permission decisions and the group of a Node.
pub fn build_router(
    permissions: Permissions,
    nodes: NodeGroupClient,
    api_base_uri: &str,
    prefix: &str,
    storage_audience: &str,
    control_plane: Arc<HostedControlPlane>,
) -> Router {
    let router_state = RouterState {
        api_base_uri: api_base_uri.to_owned(),
        permissions,
        control_plane,
        nodes,
        storage_audience: storage_audience.to_owned(),
    };
    openapi_router(router_state, prefix).into()
}

#[cfg(all(test, feature = "cli"))]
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
        let (router, node) = Box::pin(build_configured_router(&config, Arc::new(control)))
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
        assert!(data_dir.join("node/group.redb").is_file());
        node.expect("its own Node")
            .shutdown()
            .await
            .expect("stop Node");
        assert!(PathBuf::from(&root).join("identity.redb").is_file());
        assert!(!root.join("unified.redb").exists());
        fs::remove_dir_all(&root).expect("clean test root");
    }
}
