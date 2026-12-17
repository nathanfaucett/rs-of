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
    sync::Arc,
    time::Duration,
};

use crate::{
    node_create::NodeCreate,
    node_runtime::NodeRuntime,
    node_setup::{ADMISSION, Choice, NodeSetup},
    setup_store::SetupStore,
};
use axum::{
    Router,
    extract::Request,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::get,
};
use db::EmbeddedDatabase;
use reqwest::{Client, Url};
use server_common::{LocalTls, random_capability, setup_files};
use setup::join::JoinHost;
use tokio::{
    net::TcpListener,
    sync::watch,
    task::{JoinError, JoinSet},
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

const DATABASE: &str = "unified.redb";
const PROBE_PATH: &str = "/.well-known/unified-setup-probe";

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum ProxyMode {
    Portless,
    Direct,
}

pub async fn serve(
    root: PathBuf,
    ui_origin: String,
    public_origin: String,
    app_origins: Vec<String>,
    host: IpAddr,
    port: u16,
    mode: ProxyMode,
    shutdown: CancellationToken,
) -> io::Result<()> {
    let url = Url::parse(&public_origin).map_err(io::Error::other)?;
    server_common::setup_origin(&public_origin)?;
    server_common::setup_origin(&ui_origin)?;
    for app_origin in &app_origins {
        server_common::setup_origin(app_origin)?;
    }
    if mode == ProxyMode::Portless
        && !url
            .host_str()
            .is_some_and(|host| host.ends_with(".localhost"))
    {
        return Err(io::Error::other(
            "Portless setup requires a local HTTPS origin",
        ));
    }
    let root = setup_files::absolute(&root)?;
    validate_root(&root)?;
    let listener = TcpListener::bind((host, port)).await?;
    let client = LocalTls::verification_client()?;
    let proof = random_capability()?;
    let (published, router) = watch::channel::<Option<Router>>(None);
    let probe = proof.clone();
    let probing = router.clone();
    let listening = Router::new()
        .merge(signaling_server::router()?)
        .route(
            PROBE_PATH,
            get(move |headers: HeaderMap| async move {
                if probing.borrow().is_none()
                    && headers
                        .get("x-unified-setup-probe")
                        .and_then(|v| v.to_str().ok())
                        == Some(&probe)
                {
                    StatusCode::NO_CONTENT
                } else {
                    StatusCode::NOT_FOUND
                }
            }),
        )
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
    let verified = match mode {
        ProxyMode::Portless => {
            tokio::select! {
                result = verify_proxy(&client, &public_origin, &proof) => result,
                () = shutdown.cancelled() => {
                    Err(io::Error::new(io::ErrorKind::Interrupted, "setup stopped"))
                },
            }
        }
        ProxyMode::Direct => Ok(()),
    };
    let result = async {
        verified?;
        prepare_root(&root)?;
        let result = async {
            let database = open_database(&root).await?;
            let store = SetupStore::open(&database).await?;
            let node = NodeSetup::open(&root, &ui_origin, &app_origins, &public_origin, store.clone(), shutdown.clone())?;
            let mut selection = node.choice();
            published.send_replace(Some(node.router(Router::new())));
            let choice = tokio::select! {
                () = shutdown.cancelled() => return Ok(()),
                result = jobs.join_next() => return flatten(result),
                value = selection.wait_for(Option::is_some) => value.map_err(io::Error::other)?.expect("retained choice"),
            };
            match choice {
                Choice::Create => {
                    let (create, commands) = NodeCreate::open(node.clone(), store).await?;
                    published.send_replace(Some(node.router(create.router()).merge(create.owner_routes())));
                    let mut device_config =
                        device_server::AppConfig::try_from(root.join("device.yaml").as_path())
                            .map_err(io::Error::other)?;
                    if matches!(
                        &device_config.replica_storage,
                        device_service::ReplicaStorage::Managed(_)
                    ) {
                        device_config.replica_storage =
                            device_service::ReplicaStorage::Managed(root.join("replicas"));
                    }
                    jobs.spawn(create.run(NodeRuntime {
                        replica_storage: device_config.replica_storage,
                        root: root.clone(), base: public_origin, ui: ui_origin, apps: app_origins, client, database,
                    }, commands, shutdown.clone()));
                }
                Choice::Join => {
                    let join = Arc::new(JoinHost::open_for_proxy_with_journal(&ui_origin, node.admission(), Arc::new(store))?);
                    published.send_replace(Some(node.router(Router::new()).merge(join.router())));
                    node.joined(join);
                }
            }
            tokio::select! {
                () = shutdown.cancelled() => Ok(()),
                result = jobs.join_next() => flatten(result),
            }
        }.await;
        shutdown.cancel();
        drain(&mut jobs, result).await
    }.await;
    shutdown.cancel();
    drain(&mut jobs, result).await
}

async fn verify_proxy(client: &Client, origin: &str, proof: &str) -> io::Result<()> {
    let request = format!("{origin}{PROBE_PATH}");
    timeout(Duration::from_secs(10), async {
        loop {
            if client
                .get(&request)
                .header("x-unified-setup-probe", proof)
                .send()
                .await
                .is_ok_and(|response| response.status() == StatusCode::NO_CONTENT)
            {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .map_err(|_elapsed| {
        io::Error::other(
            "cannot verify the local Portless HTTPS route; check Portless and CA trust",
        )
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
        if ![ADMISSION, DATABASE, "replicas", "device.yaml"]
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
