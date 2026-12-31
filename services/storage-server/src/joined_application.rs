use std::{
    collections::BTreeSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    routing::get,
};
use data_node::DeviceReplicationPolicy;
use db::adapters::EmbeddedDatabase;
use idp_service::oauth2::verify_access_jwt;
use of_model::{
    id::Id,
    idp::contract::{introspection_response::IntrospectionResponse, jwks::Jwks},
};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use server_common::setup_files;
use storage_service::{ResourceOwner, database_runtime::DatabaseRuntime};

use crate::{
    idp_client::{IdpClient, IdpIntrospectionError},
    router::{
        health_routes,
        state::RouterState,
        storage_authorization::{StorageAuthorizationError, authorize_storage_token},
    },
    sync::{SelectedSqlOwner, sql_sync_router},
};

pub use data_node::joined_replication::JoinedReplication;
use data_node::joined_replication::{
    JoinedApplication, authority_unreachable, json, retry_interrupted,
};

pub async fn run(
    config: JoinedReplication,
    database: &EmbeddedDatabase,
    replica_root: &Path,
    shutdown: tokio_util::sync::CancellationToken,
    publish: impl FnOnce(Router) + Send,
) -> io::Result<()> {
    config
        .run(
            database,
            replica_root,
            shutdown,
            |config, databases, filesystems, readiness, authorizer| {
                let (router, retained) = router(config, database.clone(), Arc::clone(&databases))?;
                let storage = storage_routes(
                    config,
                    retained.clone(),
                    databases,
                    filesystems,
                    readiness,
                    authorizer,
                );
                publish(router.merge(storage));
                Ok(Box::new(retained))
            },
        )
        .await
}

#[derive(Clone)]
struct OwnerLookup {
    client: Client,
    storage: String,
    idp: IdpClient,
    databases: Arc<DatabaseRuntime>,
    retained: RetainedAuthorization,
}

pub fn router(
    config: &JoinedReplication,
    database: EmbeddedDatabase,
    databases: Arc<DatabaseRuntime>,
) -> io::Result<(Router, RetainedAuthorization)> {
    let local = config.key.public();
    let retained = RetainedAuthorization::open(config, database)?;
    let selected: SelectedSqlOwner = Arc::new({
        let retained = retained.clone();
        move |owner, id| retained.selected(owner, id)
    });
    let lookup = OwnerLookup {
        client: config.client.clone(),
        storage: config.storage.clone(),
        idp: issuer_verifier(config, "storage:databases", retained.clone()),
        databases: Arc::clone(&databases),
        retained: retained.clone(),
    };
    let sync = RouterState::new("", local.to_string()).with_idp_client(issuer_verifier(
        config,
        "storage:sync",
        retained.clone(),
    ));
    let router = Router::new()
        .route("/storage/databases/by-creation-key", get(owner_lookup))
        .with_state(lookup)
        .nest("/storage", health_routes(true).split_for_parts().0)
        .merge(sql_sync_router(sync, databases, Some(selected)));
    Ok((router, retained))
}

#[derive(Clone)]
struct JoinedSelections {
    storage: String,
    client: Client,
    device_id: Id,
    resources: crate::router::resources::ResourceState,
}

pub fn storage_routes(
    config: &JoinedReplication,
    retained: RetainedAuthorization,
    databases: Arc<DatabaseRuntime>,
    file_systems: Arc<
        storage_service::scoped_file_system::ScopedFileSystemRuntime<iroh::EndpointId>,
    >,
    readiness: crate::replica_readiness::ExchangeTracker,
    authorizer: data_node::LocalReplicationAuthorizer,
) -> Router {
    use crate::router::{residency, resources::ResourceState};

    let local = config.key.public();
    let mut resources = ResourceState::new(
        RouterState::new("", local.to_string()).with_idp_client(issuer_verifier(
            config,
            "storage:filesystems",
            retained,
        )),
        Some(databases),
        Some(file_systems),
        readiness,
    );
    resources.joined_policy = Some((local, authorizer));
    Router::new()
        .route(
            "/storage/filesystems/{filesystem_id}/residency",
            get(residency::get_file_system_residency).put(residency::put_file_system_residency),
        )
        .with_state(resources.clone())
        .merge(
            Router::new()
                .route("/storage/selections", get(joined_selections))
                .with_state(JoinedSelections {
                    storage: config.storage.clone(),
                    client: config.client.clone(),
                    device_id: config.device_id,
                    resources,
                }),
        )
}

async fn joined_selections(
    State(state): State<JoinedSelections>,
    Query(query): Query<of_model::server::storage::selection::SelectionQuery>,
    headers: HeaderMap,
) -> Result<Json<of_model::server::storage::selection::SelectionListResponse>, StatusCode> {
    use of_model::server::storage::selection::{ReplicaReadiness, SelectionListResponse};

    let bearer = headers.get(AUTHORIZATION).ok_or(StatusCode::UNAUTHORIZED)?;
    let response = state
        .client
        .get(format!("{}/selections", state.storage))
        .header(AUTHORIZATION, bearer)
        .query(&[
            ("deviceId", query.device_id),
            ("userId", query.user_id),
            ("applicationId", query.application_id),
        ])
        .send()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if !response.status().is_success() {
        return Err(match response.status().as_u16() {
            400 => StatusCode::BAD_REQUEST,
            401 => StatusCode::UNAUTHORIZED,
            403 => StatusCode::FORBIDDEN,
            404 => StatusCode::NOT_FOUND,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        });
    }
    let mut response: SelectionListResponse =
        response.json().await.map_err(|_| StatusCode::BAD_GATEWAY)?;
    let scope = ResourceOwner {
        user_sub: query.user_id.to_string(),
        application_id: query.application_id,
    };
    for entry in &mut response.readiness {
        entry.readiness = if query.device_id == state.device_id {
            crate::replica_readiness::inspect_local_selection(
                &state.resources,
                &scope,
                entry.resource_kind,
                entry.resource_id,
            )
            .await
        } else {
            ReplicaReadiness::Unknown
        };
    }
    Ok(Json(response))
}

fn issuer_verifier(
    config: &JoinedReplication,
    audience: &'static str,
    retained: RetainedAuthorization,
) -> IdpClient {
    let issuer = config.issuer.clone();
    let client = config.client.clone();
    IdpClient::local(move |token| {
        let client = client.clone();
        let issuer = issuer.clone();
        let retained = retained.clone();
        async move {
            let url = format!("{issuer}/.well-known/jwks.json");
            let keys = match retry_interrupted(|| json::<Jwks>(client.get(&url))).await {
                Ok(keys) => {
                    retained.update(|state| state.keys = Some(keys.clone()));
                    keys
                }
                Err(error) if authority_unreachable(&error) => retained
                    .read(|state| state.keys.clone())
                    .ok_or(IdpIntrospectionError::ServiceUnavailable)?,
                Err(_) => {
                    retained.update(|state| state.keys = None);
                    return Err(IdpIntrospectionError::ServiceUnavailable);
                }
            };
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()
                .and_then(|value| i64::try_from(value.as_secs()).ok())
                .ok_or(IdpIntrospectionError::ServiceUnavailable)?;
            let access = verify_access_jwt(&keys, &issuer, audience, &token, now)
                .map_err(|_| IdpIntrospectionError::InvalidToken)?;
            Ok(IntrospectionResponse {
                claims: access.standard_claims,
                application_id: access.application_id.to_string(),
            })
        }
    })
}

#[derive(Deserialize)]
struct CreationLookup {
    creation_key: String,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
struct Summary {
    id: Id,
    name: Option<String>,
}

async fn owner_lookup(
    State(state): State<OwnerLookup>,
    Query(query): Query<CreationLookup>,
    headers: HeaderMap,
) -> Result<Json<Summary>, StatusCode> {
    let token = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|token| !token.is_empty())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let access = authorize_storage_token(&state.idp, token)
        .await
        .map_err(|error| match error {
            StorageAuthorizationError::InvalidToken => StatusCode::UNAUTHORIZED,
            StorageAuthorizationError::ServiceUnavailable => StatusCode::SERVICE_UNAVAILABLE,
        })?;
    if !access.can_read {
        return Err(StatusCode::FORBIDDEN);
    }
    let owner = ResourceOwner {
        user_sub: access.subject.clone(),
        application_id: access
            .application_id
            .parse()
            .map_err(|_| StatusCode::UNAUTHORIZED)?,
    };
    // A resolves the creation key in the caller's owner namespace. No SQL or history is proxied.
    let key = query.creation_key;
    let response = retry_interrupted(|| {
        json(
            state
                .client
                .get(format!("{}/databases/by-creation-key", state.storage))
                .query(&[("creation_key", &key)])
                .bearer_auth(token),
        )
    })
    .await;
    let from_authority = response.is_ok();
    let resource: Summary = match response {
        Ok(resource) => resource,
        Err(error) if authority_unreachable(&error) => state
            .retained
            .read(|retained| {
                retained
                    .lookups
                    .iter()
                    .find(|lookup| lookup.owner == owner && lookup.key == key)
                    .map(|lookup| lookup.resource.clone())
            })
            .ok_or(StatusCode::NOT_FOUND)?,
        Err(error) => {
            state.retained.update(|retained| {
                retained
                    .lookups
                    .retain(|lookup| lookup.owner != owner || lookup.key != key);
            });
            return Err(
                match error
                    .get_ref()
                    .and_then(|cause| cause.downcast_ref::<reqwest::Error>())
                    .and_then(reqwest::Error::status)
                {
                    Some(
                        status @ (StatusCode::BAD_REQUEST
                        | StatusCode::UNAUTHORIZED
                        | StatusCode::FORBIDDEN
                        | StatusCode::NOT_FOUND),
                    ) => status,
                    _ => StatusCode::SERVICE_UNAVAILABLE,
                },
            );
        }
    };
    let require_selected = || {
        if !access.is_current() {
            return Err(StatusCode::UNAUTHORIZED);
        }
        if !state.retained.selected(&owner, resource.id) {
            return Err(StatusCode::NOT_FOUND);
        }
        Ok(())
    };
    require_selected()?;
    let replica = state
        .databases
        .open_existing_for_pull(&owner, resource.id)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    if replica
        .history_manifest()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .entries
        .is_empty()
    {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    require_selected()?;
    if from_authority {
        state.retained.update(|retained| {
            if retained.selected.contains(&(owner.clone(), resource.id)) {
                retained
                    .lookups
                    .retain(|entry| entry.owner != owner || entry.key != key);
                retained.lookups.push(Lookup {
                    owner,
                    key,
                    resource: resource.clone(),
                });
            }
        });
    }
    Ok(Json(resource))
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
struct Lookup {
    owner: ResourceOwner,
    key: String,
    resource: Summary,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
struct Snapshot {
    issuer: String,
    device_id: Id,
    keys: Option<Jwks>,
    selected: BTreeSet<(ResourceOwner, Id)>,
    lookups: Vec<Lookup>,
}

// Local application authority only. Native peers never use this snapshot.
#[derive(Clone)]
pub struct RetainedAuthorization(Arc<Checkpoint>);

struct Checkpoint {
    path: PathBuf,
    state: RwLock<Snapshot>,
    clean_shutdown: AtomicBool,
    _database: EmbeddedDatabase,
}

impl Drop for Checkpoint {
    fn drop(&mut self) {
        if self.clean_shutdown.load(Ordering::Relaxed)
            && let Ok(state) = self.state.get_mut()
            && let Err(error) = save_checkpoint(&self.path, state)
        {
            log::error!("Unable to store joined local authorization checkpoint: {error}");
        }
    }
}

fn consume_checkpoint(path: &Path) -> io::Result<Option<Snapshot>> {
    let bytes = match setup_files::read_private(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    // No restart may reuse this checkpoint after the Node begins observing live policy.
    fs::remove_file(path)?;
    sync_checkpoint_parent(path)?;
    Ok(serde_json::from_slice(&bytes).ok())
}

fn sync_checkpoint_parent(path: &Path) -> io::Result<()> {
    fs::File::open(path.parent().expect("checkpoint is inside the Node root"))?.sync_all()
}

fn save_checkpoint(path: &Path, state: &Snapshot) -> io::Result<()> {
    let staging = path.with_extension("tmp");
    let mut file = setup_files::private_options(false)
        .create(true)
        .truncate(true)
        .open(&staging)?;
    serde_json::to_writer(&mut file, state).map_err(io::Error::other)?;
    file.flush()?;
    file.sync_all()?;
    fs::rename(staging, path)?;
    sync_checkpoint_parent(path)
}

impl RetainedAuthorization {
    fn open(config: &JoinedReplication, database: EmbeddedDatabase) -> io::Result<Self> {
        let path = config.authorization_path.clone();
        let state = consume_checkpoint(&path)?
            .filter(|state| state.issuer == config.issuer && state.device_id == config.device_id)
            .unwrap_or_else(|| Snapshot {
                issuer: config.issuer.clone(),
                device_id: config.device_id,
                keys: None,
                selected: BTreeSet::new(),
                lookups: Vec::new(),
            });
        Ok(Self(Arc::new(Checkpoint {
            path,
            state: RwLock::new(state),
            clean_shutdown: AtomicBool::new(false),
            _database: database,
        })))
    }

    fn read<T>(&self, read: impl FnOnce(&Snapshot) -> T) -> T {
        read(
            &self
                .0
                .state
                .read()
                .expect("retained authorization lock is unpoisoned"),
        )
    }

    fn selected(&self, owner: &ResourceOwner, id: Id) -> bool {
        self.read(|state| state.selected.contains(&(owner.clone(), id)))
    }

    fn update(&self, update: impl FnOnce(&mut Snapshot)) {
        update(
            &mut self
                .0
                .state
                .write()
                .expect("retained authorization lock is unpoisoned"),
        );
    }
}
impl JoinedApplication for RetainedAuthorization {
    fn checkpoint_on_drop(&self) {
        // Wait for the last router/request reference before saving the final state.
        self.0.clean_shutdown.store(true, Ordering::Relaxed);
    }

    fn update_policy(
        &self,
        local: Option<&DeviceReplicationPolicy>,
        source: Option<&DeviceReplicationPolicy>,
        live_sql: &BTreeSet<(ResourceOwner, Id)>,
    ) {
        self.update(|state| {
            state.selected = local
                .zip(source)
                .into_iter()
                .flat_map(|(local, source)| {
                    local.resources.iter().filter(|resource| {
                        resource.kind == "sql" && source.resources.contains(resource)
                    })
                })
                .filter_map(|resource| {
                    Some((
                        ResourceOwner {
                            user_sub: resource.owner_subject.clone(),
                            application_id: resource.application_id.parse().ok()?,
                        },
                        resource.resource_id.parse().ok()?,
                    ))
                })
                .filter(|entry| live_sql.contains(entry))
                .collect();
            state.lookups.retain(|lookup| {
                state
                    .selected
                    .contains(&(lookup.owner.clone(), lookup.resource.id))
            });
        });
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{Snapshot, consume_checkpoint, save_checkpoint};
    use crate::execution_test_support::TestDirectory;
    use of_model::id::Id;
    use std::{collections::BTreeSet, fs};

    #[test]
    fn failed_checkpoint_cannot_restore_prior_authorization() {
        let root = TestDirectory::new();
        let path = root.0.join("authorization.json");
        let state = Snapshot {
            issuer: "https://example.test/idp".into(),
            device_id: Id::now_v7(),
            keys: None,
            selected: BTreeSet::from([(
                storage_service::ResourceOwner {
                    user_sub: "owner".into(),
                    application_id: Id::now_v7(),
                },
                Id::now_v7(),
            )]),
            lookups: Vec::new(),
        };
        save_checkpoint(&path, &state).expect("save clean checkpoint");
        let mut current = consume_checkpoint(&path)
            .expect("consume checkpoint")
            .expect("prior authorization");
        assert_eq!(current.selected, state.selected);
        current.selected.clear();
        fs::create_dir(path.with_extension("tmp")).expect("block checkpoint staging");
        assert!(save_checkpoint(&path, &current).is_err());
        assert!(
            consume_checkpoint(&path)
                .expect("read after failed save")
                .is_none()
        );
    }

    #[test]
    fn unreadable_checkpoint_does_not_start_with_retained_authority() {
        let root = TestDirectory::new();
        let path = root.0.join("authorization.json");
        fs::create_dir(&path).expect("invalid checkpoint type");
        assert!(consume_checkpoint(&path).is_err());
    }
}
