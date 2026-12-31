#![allow(
    clippy::too_many_lines,
    clippy::inconsistent_struct_constructor,
    reason = "first-run flow is a linear composition of setup steps"
)]
use std::{
    fs::read_dir,
    io,
    net::IpAddr,
    path::{Path, PathBuf},
};

use crate::{
    node_create::NodeCreate,
    node_runtime::NodeRuntime,
    node_setup::{ADMISSION, NodeSetup},
    serve_config::parse_public_url,
    setup_store::SetupStore,
};
use axum::{Router, extract::Request, http::StatusCode, response::IntoResponse, routing::get};
use db::EmbeddedDatabase;
use server_common::{LocalTls, setup_files};
use tokio::{
    net::TcpListener,
    sync::watch,
    task::{JoinError, JoinSet},
};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

const DATABASE: &str = "unified.redb";

pub async fn serve(
    root: PathBuf,
    ui_public_uri: String,
    public_base_url: String,
    host: IpAddr,
    port: u16,
    shutdown: CancellationToken,
) -> io::Result<()> {
    parse_public_url("public_base_url", &public_base_url)?;
    let ui_url = parse_public_url("ui_public_uri", &ui_public_uri)?;
    let ui_origin = ui_url.origin().ascii_serialization();
    let public_base_url = public_base_url.trim_end_matches('/').to_owned();
    let root = setup_files::absolute(&root)?;
    validate_root(&root)?;
    let listener = TcpListener::bind((host, port)).await?;
    let client = LocalTls::verification_client()?;
    let (published, router) = watch::channel::<Option<Router>>(None);
    let unavailable = Router::new()
        .nest("/idp", idp_server::health_routes(false).split_for_parts().0)
        .nest(
            "/management",
            management_server::health_routes(false).split_for_parts().0,
        )
        .nest(
            "/device",
            device_server::health_routes(false).split_for_parts().0,
        )
        .nest(
            "/storage",
            storage_server::health_routes(false).split_for_parts().0,
        )
        .layer(crate::node_cors());
    let listening = Router::new()
        .route("/health", get(health))
        .nest("/signaling", signaling_server::router()?)
        .fallback(move |request: Request| {
            let router = router.borrow().clone();
            async move {
                match router {
                    Some(router) => router
                        .oneshot(request)
                        .await
                        .expect("infallible unified router"),
                    None => StatusCode::SERVICE_UNAVAILABLE.into_response(),
                }
            }
        });
    let mut jobs = JoinSet::new();
    let stop = shutdown.clone();
    jobs.spawn(async move {
        axum::serve(listener, listening)
            .with_graceful_shutdown(stop.cancelled_owned())
            .await
    });
    let result = async {
        prepare_root(&root)?;
        let database = open_database(&root).await?;
        let store = SetupStore::open(&database).await?;
        let node = NodeSetup::open(
            &root,
            &ui_origin,
            &public_base_url,
            store.clone(),
            shutdown.clone(),
        )?;
        let mut selection = node.choice();
        published.send_replace(Some(
            node.router(Router::new())
                .fallback_service(unavailable.clone()),
        ));
        tokio::select! {
            () = shutdown.cancelled() => return Ok(()),
            result = jobs.join_next() => return flatten(result),
            value = selection.wait_for(Option::is_some) => drop(value.map_err(io::Error::other)?),
        }
        let (create, commands) = NodeCreate::open(node.clone(), store).await?;
        published.send_replace(Some(
            node.router(create.router())
                .merge(create.owner_routes(unavailable)),
        ));
        jobs.spawn(create.run(
            NodeRuntime {
                replica_storage: replica_storage(&root)?,
                root: root.clone(),
                base: public_base_url,
                ui: ui_public_uri,
                client,
                database,
            },
            commands,
            shutdown.clone(),
        ));
        tokio::select! {
            () = shutdown.cancelled() => Ok(()),
            result = jobs.join_next() => flatten(result),
        }
    }
    .await;
    shutdown.cancel();
    drain(&mut jobs, result).await
}

#[utoipa::path(get, path = "/health", operation_id = "node_health", responses(
    (status = 200, description = "The Unified Node HTTP listener is live; does not indicate service readiness", content_type = "text/plain", body = String)
))]
pub async fn health() -> &'static str {
    "ok"
}

fn replica_storage(root: &Path) -> io::Result<device_service::ReplicaStorage> {
    let config = device_server::AppConfig::try_from(root.join("device.yaml").as_path())
        .map_err(io::Error::other)?;
    Ok(match config.replica_storage {
        device_service::ReplicaStorage::Managed(_) => {
            device_service::ReplicaStorage::Managed(root.join("replicas"))
        }
        storage @ device_service::ReplicaStorage::Explicit(_) => storage,
    })
}

async fn open_database(root: &Path) -> io::Result<EmbeddedDatabase> {
    EmbeddedDatabase::open_file(root.join(DATABASE))
        .await
        .map_err(io::Error::other)
}

fn validate_root(root: &Path) -> io::Result<()> {
    if !setup_files::present(root)? {
        return Ok(());
    }
    for entry in read_dir(root)? {
        let name = entry?.file_name();
        if ![
            ADMISSION,
            idp_server::SIGNING_SECRET,
            DATABASE,
            "replicas",
            "device.yaml",
            "group.redb",
            "network.json",
            "network.tmp",
        ]
        .iter()
        .any(|allowed| name == *allowed)
        {
            return Err(io::Error::other(
                "unsupported retained state; preserve it and choose a fresh setup data root",
            ));
        }
    }
    if setup_files::present(&root.join(ADMISSION))? && !setup_files::present(&root.join(DATABASE))?
    {
        return Err(io::Error::other("retained Node database is missing"));
    }
    Ok(())
}

fn prepare_root(root: &Path) -> io::Result<()> {
    setup_files::create_private_directory(root, true)?;
    setup_files::require_private(root, true)?;
    validate_root(root)
}

fn flatten(result: Option<Result<io::Result<()>, JoinError>>) -> io::Result<()> {
    result
        .expect("running setup tasks")
        .map_err(io::Error::other)?
}

async fn drain(jobs: &mut JoinSet<io::Result<()>>, mut result: io::Result<()>) -> io::Result<()> {
    while let Some(job) = jobs.join_next().await {
        result = result.and(flatten(Some(job)));
    }
    result
}

#[cfg(test)]
mod tests {
    use std::{fs::Permissions, os::unix::fs::PermissionsExt};

    use super::{open_database, prepare_root};

    #[tokio::test]
    async fn database_excludes_a_second_writer_without_a_root_lock() {
        let root = tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir()
            .expect("private data directory");
        prepare_root(root.path()).expect("fresh root");
        let database = open_database(root.path()).await.expect("first database");
        open_database(root.path())
            .await
            .expect_err("second live database writer");
        drop(database);
        open_database(root.path())
            .await
            .expect("database reopen after close");
    }
}
