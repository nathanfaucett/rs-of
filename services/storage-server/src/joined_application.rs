use std::{
    collections::BTreeSet,
    fs,
    io::{self, Write},
    path::PathBuf,
    sync::{Arc, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    routing::get,
};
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
    local_replication_authorizer::DeviceReplicationPolicy,
    router::{
        state::RouterState,
        storage_authorization::{StorageAuthorizationError, authorize_storage_token},
    },
    sync::{SelectedSqlOwner, sql_sync_router},
};

use super::{JoinedReplication, authority_unreachable, json};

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
    databases: Arc<DatabaseRuntime>,
) -> (Router, RetainedAuthorization) {
    let local = config.key.public();
    let retained = RetainedAuthorization::open(config);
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
        .route("/storage/health", get(|| async { StatusCode::OK }))
        .route("/storage/databases/by-creation-key", get(owner_lookup))
        .with_state(lookup)
        .merge(sql_sync_router(sync, databases, Some(selected)));
    (router, retained)
}

fn issuer_verifier(
    config: &JoinedReplication,
    audience: &'static str,
    retained: RetainedAuthorization,
) -> IdpClient {
    let issuer = config.issuer.clone();
    let client = config.client.clone();
    IdpClient::local(move |token| {
        let request = client.get(format!("{issuer}/.well-known/jwks.json"));
        let issuer = issuer.clone();
        let retained = retained.clone();
        async move {
            let keys = match json::<Jwks>(request).await {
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
    let response = json(
        state
            .client
            .get(format!("{}/databases/by-creation-key", state.storage))
            .query(&[("creation_key", &key)])
            .bearer_auth(token),
    )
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
pub struct RetainedAuthorization {
    path: PathBuf,
    state: Arc<RwLock<Snapshot>>,
}

impl RetainedAuthorization {
    fn open(config: &JoinedReplication) -> Self {
        let path = config.authorization_path.clone();
        let state = setup_files::read_private(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Snapshot>(&bytes).ok())
            .filter(|state| state.issuer == config.issuer && state.device_id == config.device_id)
            .unwrap_or_else(|| Snapshot {
                issuer: config.issuer.clone(),
                device_id: config.device_id,
                keys: None,
                selected: BTreeSet::new(),
                lookups: Vec::new(),
            });
        Self {
            path,
            state: Arc::new(RwLock::new(state)),
        }
    }

    fn read<T>(&self, read: impl FnOnce(&Snapshot) -> T) -> T {
        read(
            &self
                .state
                .read()
                .expect("retained authorization lock is unpoisoned"),
        )
    }

    fn selected(&self, owner: &ResourceOwner, id: Id) -> bool {
        self.read(|state| state.selected.contains(&(owner.clone(), id)))
    }

    fn update(&self, update: impl FnOnce(&mut Snapshot)) {
        let mut current = self
            .state
            .write()
            .expect("retained authorization lock is unpoisoned");
        let mut next = current.clone();
        update(&mut next);
        if *current != next {
            if let Err(error) = self.save(&next) {
                log::error!("Unable to store joined local authorization: {error}");
                let _ = fs::remove_file(&self.path);
                next.keys = None;
                next.selected.clear();
                next.lookups.clear();
            }
            *current = next;
        }
    }

    fn save(&self, next: &Snapshot) -> io::Result<()> {
        let staging = self.path.with_extension("tmp");
        let mut file = setup_files::private_options(false)
            .create(true)
            .truncate(true)
            .open(&staging)?;
        serde_json::to_writer(&mut file, next).map_err(io::Error::other)?;
        file.flush()?;
        file.sync_all()?;
        fs::rename(staging, &self.path)?;
        #[cfg(unix)]
        fs::File::open(
            self.path
                .parent()
                .expect("authorization path is inside the Node root"),
        )?
        .sync_all()?;
        Ok(())
    }

    pub fn update_policy(
        &self,
        local: Option<&DeviceReplicationPolicy>,
        source: Option<&DeviceReplicationPolicy>,
    ) {
        self.update(|state| {
            state.selected = local
                .zip(source)
                .into_iter()
                .flat_map(|(local, source)| {
                    local
                        .resources
                        .iter()
                        .filter(|resource| source.resources.contains(resource))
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
                .collect();
            state.lookups.retain(|lookup| {
                state
                    .selected
                    .contains(&(lookup.owner.clone(), lookup.resource.id))
            });
        });
    }
}
