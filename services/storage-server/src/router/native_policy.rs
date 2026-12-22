use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{Json, extract::State, http::StatusCode};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use file_system::resource::FileSystemId;
use iroh::{EndpointId, Signature};
use of_model::{
    server::storage::native_replication::{
        NativeReplicationChallengeResponse, NativeReplicationDevice,
        NativeReplicationPolicyRequest, NativeReplicationPolicyResponse, NativeReplicationResource,
    },
    server::storage::selection::Selection,
    storage::resource_catalog::ResourceKind,
};
use tokio::sync::Mutex;

use super::resources::{ResourceState, StorageNamespace};

const CHALLENGE_TTL: Duration = Duration::from_mins(5);
const MAX_CHALLENGES: usize = 128;

#[derive(Clone, Default)]
pub(super) struct NativePolicyState {
    challenges: Arc<Mutex<BTreeMap<String, Instant>>>,
}

#[utoipa::path(
    post,
    path = "/storage/native/replication/policy/challenge",
    responses(
        (status = 200, description = "Single-use challenge for an endpoint-key proof", body = NativeReplicationChallengeResponse),
        (status = 503, description = "Storage policy is unavailable")
    ),
    tag = "native-replication"
)]
pub async fn native_replication_challenge(
    State(state): State<ResourceState>,
) -> Result<Json<NativeReplicationChallengeResponse>, StatusCode> {
    if state.databases.is_none() || state.router.device_client.is_none() {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    let challenge =
        server_common::random_capability().map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let now = Instant::now();
    let mut challenges = state.native_policy.challenges.lock().await;
    challenges.retain(|_, issued| now.duration_since(*issued) < CHALLENGE_TTL);
    if challenges.len() >= MAX_CHALLENGES
        && let Some(oldest) = challenges
            .iter()
            .min_by_key(|(_, issued)| *issued)
            .map(|(challenge, _)| challenge.clone())
    {
        challenges.remove(&oldest);
    }
    challenges.insert(challenge.clone(), now);
    drop(challenges);
    Ok(Json(NativeReplicationChallengeResponse { challenge }))
}

#[utoipa::path(
    post,
    path = "/storage/native/replication/policy",
    request_body = NativeReplicationPolicyRequest,
    responses(
        (status = 200, description = "Current Device and exact Resource Selection policy", body = NativeReplicationPolicyResponse),
        (status = 400, description = "Invalid request"),
        (status = 403, description = "Invalid, expired, replayed, or unauthorized endpoint proof"),
        (status = 503, description = "Storage policy is unavailable")
    ),
    tag = "native-replication"
)]
pub async fn native_replication_policy(
    State(state): State<ResourceState>,
    request: Result<Json<NativeReplicationPolicyRequest>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<NativeReplicationPolicyResponse>, StatusCode> {
    let Json(request) = request.map_err(|_| StatusCode::BAD_REQUEST)?;
    let databases = state
        .databases
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let file_systems = state
        .file_systems
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let device_client = state
        .router
        .device_client
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let endpoint = request
        .endpoint_id
        .parse::<EndpointId>()
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    if endpoint.to_string() != request.endpoint_id {
        return Err(StatusCode::BAD_REQUEST);
    }
    verify_proof(&request, endpoint)?;

    let now = Instant::now();
    let mut challenges = state.native_policy.challenges.lock().await;
    let valid = challenges
        .remove(&request.challenge)
        .is_some_and(|issued| now.duration_since(issued) < CHALLENGE_TTL);
    drop(challenges);
    if !valid {
        return Err(StatusCode::FORBIDDEN);
    }

    let mut devices = Vec::new();
    let mut device_identities = Vec::new();
    for endpoint_id in device_client
        .approved_device_endpoints()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    {
        let endpoint_id = endpoint_id
            .parse::<EndpointId>()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let identity = device_client
            .endpoint_identity(endpoint_id)
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        devices.push(NativeReplicationDevice {
            device_id: identity.device_id,
            endpoint_id: endpoint_id.to_string(),
        });
        device_identities.push(identity);
    }
    let local = device_identities
        .iter()
        .find(|identity| identity.endpoint_id == request.endpoint_id)
        .ok_or(StatusCode::FORBIDDEN)?;
    if !local.admin_allowed {
        return Err(StatusCode::FORBIDDEN);
    }
    let device = NativeReplicationDevice {
        device_id: local.device_id,
        endpoint_id: request.endpoint_id,
    };

    let mut selections = databases
        .selections()
        .list_device(local.device_id)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let resource_key = |selection: &Selection| {
        (
            selection.user_id,
            selection.application_id,
            selection.resource_kind,
            selection.resource_id,
        )
    };
    let mut resources = Vec::new();
    let mut local_resource_keys = BTreeSet::new();
    for selection in &selections {
        let scope = StorageNamespace {
            user_sub: selection.user_id.to_string(),
            application_id: selection.application_id,
        };
        let deleted = match selection.resource_kind {
            ResourceKind::Sql => {
                let live = databases
                    .get(&scope, selection.resource_id)
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
                    .is_some();
                let deleted = databases
                    .is_tombstoned(&scope, selection.resource_id)
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
                if !live && !deleted {
                    continue;
                }
                deleted
            }
            ResourceKind::Kv => {
                let live = databases
                    .get_kv(&scope, selection.resource_id)
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
                    .is_some();
                let deleted = databases
                    .is_kv_tombstoned(&scope, selection.resource_id)
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
                if !live && !deleted {
                    continue;
                }
                deleted
            }
            ResourceKind::FileSystem => {
                let id = FileSystemId::parse(&selection.resource_id.to_string())
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
                let live = file_systems
                    .list_registered_resources(&scope)
                    .await
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
                    .iter()
                    .any(|resource| resource.id == id);
                let deleted = file_systems
                    .is_tombstoned(&scope, id)
                    .await
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
                if !live && !deleted {
                    continue;
                }
                deleted
            }
        };
        local_resource_keys.insert(resource_key(selection));
        resources.push(NativeReplicationResource {
            user_id: selection.user_id,
            application_id: selection.application_id,
            resource_kind: selection.resource_kind,
            resource_id: selection.resource_id,
            deleted,
        });
    }
    selections.retain(|selection| local_resource_keys.contains(&resource_key(selection)));
    for identity in device_identities
        .iter()
        .filter(|identity| identity.device_id != local.device_id && identity.admin_allowed)
    {
        selections.extend(
            databases
                .selections()
                .list_device(identity.device_id)
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
                .into_iter()
                .filter(|selection| local_resource_keys.contains(&resource_key(selection))),
        );
    }

    Ok(Json(NativeReplicationPolicyResponse {
        device,
        devices,
        resources,
        selections,
    }))
}

fn verify_proof(
    request: &NativeReplicationPolicyRequest,
    endpoint: EndpointId,
) -> Result<(), StatusCode> {
    if request.challenge.is_empty() || request.challenge.len() > 512 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let signature = URL_SAFE_NO_PAD
        .decode(&request.signature)
        .map_err(|_| StatusCode::FORBIDDEN)?;
    let signature = Signature::try_from(signature.as_slice()).map_err(|_| StatusCode::FORBIDDEN)?;
    let payload = format!(
        "storage-native-policy-v1\n{}\n{}",
        request.endpoint_id, request.challenge
    );
    endpoint
        .verify(payload.as_bytes(), &signature)
        .map_err(|_| StatusCode::FORBIDDEN)
}

#[cfg(test)]
mod tests {
    use iroh::SecretKey;

    use super::*;

    #[test]
    fn proof_binds_the_exact_endpoint_and_challenge() {
        let secret = SecretKey::generate();
        let request = NativeReplicationPolicyRequest {
            endpoint_id: secret.public().to_string(),
            challenge: "single-use".into(),
            signature: URL_SAFE_NO_PAD.encode(
                secret
                    .sign(
                        format!("storage-native-policy-v1\n{}\nsingle-use", secret.public())
                            .as_bytes(),
                    )
                    .to_bytes(),
            ),
        };
        verify_proof(&request, secret.public()).expect("valid endpoint proof");
        let mut replay = request.clone();
        replay.challenge = "other".into();
        assert!(verify_proof(&replay, secret.public()).is_err());
        assert!(verify_proof(&request, SecretKey::generate().public()).is_err());
    }
}
