use std::{
    collections::BTreeMap,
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
use iroh::EndpointId;
use of_model::{
    id::Id,
    idp::contract::{introspection_response::IntrospectionResponse, jwks::Jwks},
};
use reqwest::Client;
use serde::Deserialize;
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

use super::{JoinedReplication, json};

#[derive(Clone)]
struct OwnerLookup {
    client: Client,
    storage: String,
    idp: IdpClient,
    databases: Arc<DatabaseRuntime>,
    selected: SelectedSqlOwner,
}

pub fn router(
    config: &JoinedReplication,
    databases: Arc<DatabaseRuntime>,
    policy: Arc<RwLock<Option<BTreeMap<EndpointId, DeviceReplicationPolicy>>>>,
) -> Router {
    let local = config.key.public();
    let source = config.accepting_endpoint;
    let selected: SelectedSqlOwner = Arc::new(move |owner, id| {
        let policy = policy.read().expect("joined policy lock is unpoisoned");
        policy.as_ref().is_some_and(|policy| {
            let application = owner.application_id.to_string();
            let resource = id.to_string();
            [local, source].into_iter().all(|endpoint| {
                policy.get(&endpoint).is_some_and(|device| {
                    device.resources.iter().any(|selection| {
                        selection.owner_subject == owner.user_sub
                            && selection.application_id == application
                            && selection.kind == "sql"
                            && selection.resource_id == resource
                    })
                })
            })
        })
    });
    let lookup = OwnerLookup {
        client: config.client.clone(),
        storage: config.storage.clone(),
        idp: issuer_verifier(config, "storage:databases"),
        databases: Arc::clone(&databases),
        selected: Arc::clone(&selected),
    };
    let sync = RouterState::new("", local.to_string())
        .with_idp_client(issuer_verifier(config, "storage:sync"));
    Router::new()
        .route("/storage/health", get(|| async { StatusCode::OK }))
        .route("/storage/databases/by-creation-key", get(owner_lookup))
        .with_state(lookup)
        .merge(sql_sync_router(sync, databases, Some(selected)))
}

fn issuer_verifier(config: &JoinedReplication, audience: &'static str) -> IdpClient {
    let issuer = config.issuer.clone();
    let client = config.client.clone();
    IdpClient::local(move |token| {
        let request = client.get(format!("{issuer}/.well-known/jwks.json"));
        let issuer = issuer.clone();
        async move {
            let keys: Jwks = json(request)
                .await
                .map_err(|_| IdpIntrospectionError::ServiceUnavailable)?;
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

#[derive(Deserialize, serde::Serialize)]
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
    let resource: Summary = json(
        state
            .client
            .get(format!("{}/databases/by-creation-key", state.storage))
            .query(&[("creation_key", query.creation_key)])
            .bearer_auth(token),
    )
    .await
    .map_err(|error| {
        match error
            .get_ref()
            .and_then(|cause| cause.downcast_ref::<reqwest::Error>())
            .and_then(reqwest::Error::status)
        {
            Some(StatusCode::BAD_REQUEST) => StatusCode::BAD_REQUEST,
            Some(StatusCode::UNAUTHORIZED) => StatusCode::UNAUTHORIZED,
            Some(StatusCode::FORBIDDEN) => StatusCode::FORBIDDEN,
            Some(StatusCode::NOT_FOUND) => StatusCode::NOT_FOUND,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        }
    })?;
    let require_selected = || {
        if !access.is_current() {
            return Err(StatusCode::UNAUTHORIZED);
        }
        if !(state.selected)(&owner, resource.id) {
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
    Ok(Json(resource))
}
