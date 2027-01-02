use std::{fmt, io, path::Path, sync::Arc, thread};

use axum::Router;
use data_node::{AccountStores, NodeGroup, StorageReplicationRuntime, resources::Resources};
use db::adapters::EmbeddedDatabase;
use iroh::{EndpointId, SecretKey};
use management_service::{
    ManagementService,
    ofdb::{DbPermissionRepo, DbRoleRepo},
};
use of_model::id::Id;
use storage_service::{
    database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio::runtime::Builder;
use tokio_util::sync::CancellationToken;

#[cfg(feature = "sync")]
use crate::sync::sync_router;
use crate::{
    DataProtocolHandler,
    idp_client::IdpClient,
    router::{
        openapi_router::openapi_router,
        resources::{local_resources, resource_router_with},
        state::RouterState,
    },
};

pub struct StorageRuntime {
    router: Router,
    replication: Option<StorageReplicationRuntime>,
    cancellation_token: CancellationToken,
}

impl fmt::Debug for StorageRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StorageRuntime").finish_non_exhaustive()
    }
}

impl StorageRuntime {
    pub fn router(&self) -> Router {
        self.router.clone()
    }

    pub fn data_handler(&self) -> Option<DataProtocolHandler> {
        self.replication
            .as_ref()
            .map(StorageReplicationRuntime::data_handler)
    }

    /// Starts configured replication tasks.
    pub fn start_background_tasks(&mut self) {
        if let Some(replication) = self.replication.as_mut() {
            replication.start_sync(self.cancellation_token.clone(), false);
        }
    }

    /// Stops configured replication tasks.
    ///
    /// # Errors
    /// Returns an error if replication shutdown fails.
    pub async fn shutdown(self) -> io::Result<()> {
        self.cancellation_token.cancel();
        if let Some(replication) = self.replication {
            replication.shutdown().await?;
        }
        Ok(())
    }
}

/// Builds local Storage with shared control state and a Device-configured Replica root.
///
/// # Errors
/// Returns an error for mismatched injected state or owner initialization failure.
pub async fn build_local_runtime(
    data_dir: &Path,
    replica_root: &Path,
    idp_base: &str,
    db: Option<Arc<ofdb_sql::Database>>,
    shared_storage: Option<ofdb_sql::SharedHost>,
    http_client: Option<reqwest::Client>,
) -> io::Result<StorageRuntime> {
    build_local_runtime_inner(
        data_dir,
        replica_root,
        idp_base,
        db,
        shared_storage,
        http_client,
        None,
    )
    .await
}

/// Builds local Storage with the Management policy used by the seeded test composition.
///
/// # Errors
/// Returns an error for mismatched injected state or owner initialization failure.
pub async fn build_local_runtime_with_management(
    data_dir: &Path,
    replica_root: &Path,
    idp_base: &str,
    db: Option<Arc<ofdb_sql::Database>>,
    shared_storage: Option<ofdb_sql::SharedHost>,
    http_client: Option<reqwest::Client>,
    management_application_id: Id,
) -> io::Result<StorageRuntime> {
    build_local_runtime_inner(
        data_dir,
        replica_root,
        idp_base,
        db,
        shared_storage,
        http_client,
        Some(management_application_id),
    )
    .await
}

async fn build_local_runtime_inner(
    data_dir: &Path,
    replica_root: &Path,
    idp_base: &str,
    db: Option<Arc<ofdb_sql::Database>>,
    shared_storage: Option<ofdb_sql::SharedHost>,
    http_client: Option<reqwest::Client>,
    management_application_id: Option<Id>,
) -> io::Result<StorageRuntime> {
    let (client, storage) = match (db, shared_storage) {
        (Some(database), Some(storage)) => (database.client(), storage),
        (None, None) => {
            let database = db::local_database(data_dir, None).await?;
            (database.client(), database.storage())
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "shared SQL database and retained storage must be provided together",
            ));
        }
    };
    let peer = local_peer(client.clone())?;
    let storage_base = format!("{}/storage", idp_base.trim_end_matches("/idp"));
    let idp = IdpClient::new(
        idp_base,
        "01a22309-c40d-76f8-9d1a-816e5b0fbeb6",
        "local-password",
        idp_base,
        idp_base,
    )
    .map_err(io::Error::other)?;
    let idp = match http_client {
        Some(client) => idp.with_http_client(client),
        None => idp,
    };
    let mut state = RouterState::new(storage_base, peer.to_string()).with_idp_client(idp);
    if let Some(application_id) = management_application_id {
        state = state.with_management_policy(
            ManagementService::new(
                DbPermissionRepo::new(client.clone()),
                DbRoleRepo::new(client.clone()),
            ),
            application_id,
        );
    }
    build_runtime_inner(
        state,
        data_dir,
        replica_root,
        "/storage",
        "",
        None,
        Some(peer),
        CancellationToken::new(),
        Some((&storage, client)),
    )
}

fn local_peer(client: ofdb_sql::Client) -> io::Result<EndpointId> {
    thread::spawn(move || {
        Builder::new_current_thread().build()?.block_on(async {
            client.execute_sql("CREATE TABLE IF NOT EXISTS local_storage_peer (id UUID PRIMARY KEY, public_key TEXT NOT NULL)", None).await.map_err(io::Error::other)?;
            let rows = client.execute_sql("SELECT public_key FROM local_storage_peer", None).await.map_err(io::Error::other)?;
            match rows[0].rows.as_slice() {
                [] => {
                    let peer = SecretKey::generate().public();
                    client.execute_sql(&format!("INSERT INTO local_storage_peer (public_key) VALUES ('{peer}')"), None).await.map_err(io::Error::other)?;
                    Ok(peer)
                }
                [row] => {
                    let value: String = ofdb_sql::decode(&row.values[0], "public_key").map_err(|error| io::Error::other(error.to_string()))?;
                    value.parse().map_err(io::Error::other)
                }
                _ => Err(io::Error::new(io::ErrorKind::InvalidData, "multiple local Storage peers")),
            }
        })
    }).join().map_err(|_error| io::Error::other("local Storage identity worker panicked"))?
}

/// Builds Storage without a network endpoint, so it has no File Systems.
///
/// # Errors
/// Returns an error if resource runtimes cannot open retained state.
pub fn build_runtime(
    state: RouterState,
    data_dir: &Path,
    replica_root: &Path,
    api_prefix: &str,
    resource_prefix: &str,
    cancellation_token: CancellationToken,
) -> io::Result<StorageRuntime> {
    build_runtime_inner(
        state,
        data_dir,
        replica_root,
        api_prefix,
        resource_prefix,
        None,
        None,
        cancellation_token,
        None,
    )
}

/// HTTPS Storage consumes the Management endpoint's current policy without owning its key.
///
/// # Errors
/// Returns an error if resource runtimes cannot open retained state.
pub fn build_http_runtime(
    state: RouterState,
    data_dir: &Path,
    replica_root: &Path,
    api_prefix: &str,
    management_endpoint: EndpointId,
    cancellation_token: CancellationToken,
) -> io::Result<StorageRuntime> {
    build_runtime_inner(
        state,
        data_dir,
        replica_root,
        api_prefix,
        "",
        None,
        Some(management_endpoint),
        cancellation_token,
        None,
    )
}

/// Builds HTTPS Storage on a shared embedded database with the supplied `IdP` client.
///
/// # Errors
/// Returns an error if resource runtimes cannot open retained state.
pub fn build_shared_http_runtime(
    state: RouterState,
    data_dir: &Path,
    replica_root: &Path,
    api_prefix: &str,
    management_endpoint: EndpointId,
    database: &EmbeddedDatabase,
    cancellation_token: CancellationToken,
) -> io::Result<StorageRuntime> {
    build_runtime_inner(
        state,
        data_dir,
        replica_root,
        api_prefix,
        "",
        None,
        Some(management_endpoint),
        cancellation_token,
        Some((&database.storage, database.client())),
    )
}

/// Builds shared HTTP Storage that syncs its Resources with the other Nodes of `group`.
///
/// # Errors
/// Returns an error if Storage cannot open its retained state.
pub fn build_shared_http_runtime_with_group(
    state: RouterState,
    data_dir: &Path,
    replica_root: &Path,
    api_prefix: &str,
    database: &EmbeddedDatabase,
    group: Arc<NodeGroup>,
    accounts: Arc<AccountStores>,
    cancellation_token: CancellationToken,
) -> io::Result<StorageRuntime> {
    let endpoint = group.endpoint_id();
    build_runtime_inner(
        state,
        data_dir,
        replica_root,
        api_prefix,
        "",
        Some((group, accounts)),
        Some(endpoint),
        cancellation_token,
        Some((&database.storage, database.client())),
    )
}

fn build_runtime_inner(
    state: RouterState,
    data_dir: &Path,
    replica_root: &Path,
    api_prefix: &str,
    resource_prefix: &str,
    group: Option<(Arc<NodeGroup>, Arc<AccountStores>)>,
    endpoint: Option<EndpointId>,
    cancellation_token: CancellationToken,
    shared: Option<(&ofdb_sql::SharedHost, ofdb_sql::Client)>,
) -> io::Result<StorageRuntime> {
    let (databases, shared_storage) = match shared {
        Some((storage, client)) => (
            DatabaseRuntime::with_shared_control(storage.clone(), client, replica_root.to_owned())?,
            Some(storage),
        ),
        None => (
            DatabaseRuntime::new(&data_dir.join("databases"), replica_root)?,
            None,
        ),
    };
    let databases = Arc::new(databases);
    let file_systems = endpoint
        .map(|endpoint| {
            shared_storage
                .map_or_else(
                    || {
                        ScopedFileSystemRuntime::new(
                            data_dir.join("filesystems"),
                            replica_root,
                            endpoint,
                        )
                    },
                    |storage| {
                        ScopedFileSystemRuntime::with_shared(
                            storage.clone(),
                            replica_root,
                            endpoint,
                        )
                    },
                )
                .map(Arc::new)
        })
        .transpose()
        .map_err(io::Error::other)?;

    let replication = group
        .zip(file_systems.clone())
        .map(|((group, accounts), file_systems)| {
            StorageReplicationRuntime::start(
                group,
                Arc::clone(&databases),
                file_systems,
                accounts,
                cancellation_token.clone(),
            )
        });

    let resources = local_resources(Some(databases), file_systems);
    Ok(StorageRuntime {
        router: storage_router(state, resources, api_prefix, resource_prefix),
        replication,
        cancellation_token,
    })
}

/// Builds Storage without local data. Resources stay on the Node.
#[must_use]
pub fn build_node_runtime(
    state: RouterState,
    resources: Resources,
    api_prefix: &str,
    cancellation_token: CancellationToken,
) -> StorageRuntime {
    StorageRuntime {
        router: storage_router(state, resources, api_prefix, ""),
        replication: None,
        cancellation_token,
    }
}

fn storage_router(
    state: RouterState,
    resources: Resources,
    api_prefix: &str,
    resource_prefix: &str,
) -> Router {
    let resource_routes = resource_router_with(state.clone(), resources.clone());
    let resource_routes = if resource_prefix.is_empty() {
        resource_routes
    } else {
        Router::new().nest(resource_prefix, resource_routes)
    };
    let router = openapi_router(state.clone(), api_prefix)
        .split_for_parts()
        .0
        .merge(resource_routes);
    #[cfg(feature = "sync")]
    let router = router.merge(sync_router(state, resources));
    router
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    use axum::{body::Body, http::Request};

    use tower::ServiceExt;

    use crate::router::state::RouterState;
    use crate::runtime::build_runtime;

    #[tokio::test]
    async fn unified_prefix_does_not_repeat_storage_path() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time is after Unix epoch")
            .as_nanos();
        let data_dir =
            std::env::temp_dir().join(format!("storage-runtime-{}-{unique}", std::process::id()));
        let replica_root = data_dir.join("device-replicas");
        let missing = build_runtime(
            RouterState::new("http://storage.local", ""),
            &data_dir,
            &replica_root,
            "/storage",
            "",
            tokio_util::sync::CancellationToken::new(),
        )
        .expect_err("missing Replica root must fail");
        assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
        assert!(!data_dir.exists());
        fs::create_dir_all(&replica_root).expect("test Replica root");
        let runtime = build_runtime(
            RouterState::new(
                "http://storage.local",
                iroh::SecretKey::generate().public().to_string(),
            ),
            &data_dir,
            &replica_root,
            "/storage",
            "",
            tokio_util::sync::CancellationToken::new(),
        )
        .expect("build Storage runtime");

        let router = runtime.router();
        let response = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/storage/databases")
                    .header(axum::http::header::AUTHORIZATION, "Bearer token")
                    .body(Body::empty())
                    .expect("build storage route request"),
            )
            .await
            .expect("call storage route");
        assert_eq!(
            response.status(),
            axum::http::StatusCode::SERVICE_UNAVAILABLE
        );

        let response = router
            .oneshot(
                Request::builder()
                    .uri("/storage/storage/databases")
                    .body(Body::empty())
                    .expect("build duplicate-prefix request"),
            )
            .await
            .expect("call duplicate-prefix route");
        assert_eq!(response.status(), axum::http::StatusCode::NOT_FOUND);

        runtime.shutdown().await.expect("stop Storage runtime");
        fs::remove_dir_all(data_dir).expect("remove temporary Storage data");
    }
}
