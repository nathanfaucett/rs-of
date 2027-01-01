use std::{io, sync::Arc, time::Duration};

use axum::{
    Router,
    extract::Request,
    http::{HeaderName, HeaderValue},
    middleware::{self, Next},
};
use db::adapters::EmbeddedDatabase;
use reqwest::{Client, redirect::Policy};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::compose_router;

use std::{net::SocketAddr, path::PathBuf};

#[derive(Clone, Debug)]
pub struct UnifiedConfig {
    pub listen_addr: SocketAddr,
    pub public_base_url: Option<String>,
    pub data_dir: PathBuf,
    pub origin: String,
    pub seed: Option<SeedConfig>,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeedConfig {
    pub users: Vec<SeedUser>,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeedUser {
    pub username: String,
    pub password: String,
}

fn base_url(config: &UnifiedConfig) -> String {
    config
        .public_base_url
        .clone()
        .unwrap_or_else(|| format!("http://{}", config.listen_addr))
        .trim_end_matches('/')
        .to_owned()
}

/// Builds the four-owner seeded fixture over one retained database.
///
/// # Errors
/// Returns an error for invalid configuration, database failure, or owner initialization failure.
pub async fn compose_seeded_router(config: &UnifiedConfig) -> io::Result<Router> {
    if !config.listen_addr.ip().is_loopback() || config.listen_addr.port() == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the seeded fixture requires a fixed loopback address",
        ));
    }
    let http_client = Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(io::Error::other)?;
    let replica_storage = device_service::ReplicaStorage::Managed(config.data_dir.join("replicas"));
    let replica_root =
        replica_storage.prepare(!config.data_dir.join("unified.redb").try_exists()?)?;
    let shared_db = Arc::new(
        EmbeddedDatabase::open(&config.data_dir)
            .await
            .map_err(io::Error::other)?,
    );
    let shared_database = shared_db.database.clone();
    let base = base_url(config);
    let idp_base = format!("{base}/idp");
    let device_base = format!("{base}/device");
    let storage_base = format!("{base}/storage");
    let port = config.listen_addr.port();
    let (idp, management_application_id) =
        idp_server::build_seeded_router_with_management_application(
            &config.data_dir,
            &idp_base,
            &config.origin,
            // The IdP fixture picks its own browser application origin; the Node
            // never learns where a browser application is served.
            &[],
            Some(Arc::new(shared_database.clone())),
            Some(shared_db.storage.clone()),
            &config.seed.as_ref().map_or_default(|seed| {
                seed.users
                    .iter()
                    .map(|user| (user.username.clone(), user.password.clone()))
                    .collect::<Vec<_>>()
            }),
        )
        .await?;
    let node_root = config.data_dir.join("node");
    let nodes = data_node::NodeGroup::create(
        &node_root,
        data_node::device_key(&node_root, true)?,
        "My Node",
    )
    .await?;
    let device = device_server::build_local_router(
        shared_db.client(),
        nodes,
        &idp_base,
        Some(http_client.clone()),
    )?;
    let management = management_server::build_local_router(
        &config.data_dir.join("management"),
        port,
        &idp_base,
        Some(Arc::new(shared_db.database.clone())),
        Some(http_client.clone()),
    )
    .await?;
    let management_application_id = management_application_id
        .ok_or_else(|| io::Error::other("seeded fixture has no Management Application"))?;
    let storage = storage_server::build_local_runtime_with_management(
        &config.data_dir.join("storage"),
        replica_root,
        &idp_base,
        &device_base,
        Some(Arc::new(shared_db.database.clone())),
        Some(shared_db.storage.clone()),
        Some(http_client),
        management_application_id,
    )
    .await?;
    let fixture = HeaderName::from_static("x-of-seeded-fixture");
    let idp = idp.layer(middleware::from_fn({
        let fixture = fixture.clone();
        move |request: Request, next: Next| {
            let fixture = fixture.clone();
            async move {
                let discovery = request.uri().path() == "/idp/.well-known/openid-configuration";
                let mut response = next.run(request).await;
                if discovery && response.status().is_success() {
                    response
                        .headers_mut()
                        .insert(fixture, HeaderValue::from_static("1"));
                }
                response
            }
        }
    }));
    // The seeded composition answers every browser origin, like the real Node.
    let cors = crate::node_cors().expose_headers([fixture]);
    // The seeded composition has no Create journals. Publish only its configured owner bases.
    let bases =
        serde_json::json!({"issuer": idp_base, "device": device_base, "storage": storage_base});
    let evidence = axum::routing::get(move || {
        let bases = bases.clone();
        async move {
            (
                [(axum::http::header::CACHE_CONTROL, "no-store")],
                axum::Json(bases),
            )
        }
    });
    let idp = idp.route("/idp/setup/seeded-installation", evidence.clone());
    let storage = storage
        .router()
        .route("/storage/setup/seeded-installation", evidence);
    Ok(compose_router(idp, management, device, storage)
        .nest("/signaling", signaling_server::router()?)
        .layer(cors))
}

/// Serves the seeded fixture until cancellation.
///
/// # Errors
/// Returns an error if the listener, composition, or HTTP server fails.
pub async fn serve_seeded(
    config: UnifiedConfig,
    cancellation: CancellationToken,
) -> io::Result<()> {
    let listener = TcpListener::bind(config.listen_addr).await?;
    let router = compose_seeded_router(&config).await?;
    axum::serve(listener, router)
        .with_graceful_shutdown(cancellation.cancelled_owned())
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_base_uses_public_url_when_proxy_supplies_one() {
        let mut config = UnifiedConfig {
            listen_addr: "127.0.0.1:4000".parse().expect("loopback address"),
            public_base_url: Some("https://unified.localhost:1355/".into()),
            data_dir: ".data".into(),
            origin: "http://localhost:5173".into(),
            seed: None,
        };
        assert_eq!(base_url(&config), "https://unified.localhost:1355");

        config.public_base_url = None;
        assert_eq!(base_url(&config), "http://127.0.0.1:4000");
    }
}
