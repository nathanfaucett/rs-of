use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
    sync::{Arc, RwLock},
    time::Duration,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use db::adapters::EmbeddedDatabase;
use iroh::{EndpointAddr, EndpointId, SecretKey, address_lookup::MemoryLookup, endpoint::presets};
use iroh_chain::{EndpointIdStore, Server};
use of_model::{
    device::contract::device_state::DeviceState,
    id::Id,
    server::storage::native_replication::{
        NativeReplicationChallengeResponse, NativeReplicationPolicyRequest,
        NativeReplicationPolicyResponse,
    },
    storage::resource_catalog::ResourceKind,
};
use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, de::DeserializeOwned};
use storage_service::{
    ResourceOwner, database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::{
    local_replication_authorizer::{
        DeviceReplicationPolicy, LocalReplicationAuthorizer, PolicyError, ReplicaResource,
    },
    replication_runtime::StorageReplicationRuntime,
};

#[cfg(feature = "sync")]
#[path = "joined_application.rs"]
mod application;

/// The retained binding of an approved joined Device to its accepting Node.
pub struct JoinedReplication {
    pub client: Client,
    pub issuer: String,
    pub storage: String,
    pub device: String,
    pub device_id: Id,
    pub accepting_endpoint: EndpointId,
    pub key: SecretKey,
    pub authorization_path: std::path::PathBuf,
}

impl JoinedReplication {
    /// Runs native replication and publishes the Joined Node application routes.
    pub async fn run(
        self,
        database: &EmbeddedDatabase,
        replica_root: &Path,
        shutdown: CancellationToken,
        publish_application: impl FnOnce(axum::Router) + Send,
    ) -> io::Result<()> {
        let local = self.key.public();
        let accepting = self.accepting_endpoint;
        if local == accepting {
            return Err(io::Error::other(
                "joined and accepting endpoints must differ",
            ));
        }
        let databases = Arc::new(DatabaseRuntime::with_shared_control(
            database.storage.clone(),
            database.client(),
            replica_root.to_owned(),
        )?);
        let filesystems = Arc::new(ScopedFileSystemRuntime::with_shared(
            database.storage.clone(),
            replica_root,
            local,
        )?);
        let server = Server::bind_with_secret_key(
            presets::Minimal,
            self.key.clone(),
            EndpointIdStore::new(),
        )
        .await
        .map_err(io::Error::other)?;
        let addresses = MemoryLookup::new();
        server
            .endpoint()
            .address_lookup()
            .map_err(io::Error::other)?
            .add(addresses.clone());
        let policy = Arc::new(RwLock::new(
            None::<BTreeMap<EndpointId, DeviceReplicationPolicy>>,
        ));
        let authorizer = LocalReplicationAuthorizer::new({
            let policy = Arc::clone(&policy);
            move |endpoint| {
                let result = policy
                    .read()
                    .expect("joined policy lock is unpoisoned")
                    .as_ref()
                    .ok_or_else(|| {
                        PolicyError::Unavailable("joined Device policy unavailable".to_owned())
                    })
                    .and_then(|policy| policy.get(&endpoint).cloned().ok_or(PolicyError::Denied));
                async move { result }
            }
        });
        let readiness = crate::replica_readiness::ExchangeTracker::default();
        let mut runtime = StorageReplicationRuntime::start(
            server.clone(),
            authorizer.clone(),
            None,
            Arc::clone(&databases),
            Arc::clone(&filesystems),
            readiness.clone(),
            shutdown.clone(),
        );
        let (changes, receiver) = watch::channel(());
        let fence = runtime.set_remote_policy_changes(receiver);
        runtime.start_sync(shutdown.clone())?;
        #[cfg(feature = "sync")]
        let application = {
            let (router, retained) =
                application::router(&self, database.clone(), Arc::clone(&databases))?;
            let local_storage = application::storage_routes(
                &self,
                retained.clone(),
                databases,
                filesystems,
                readiness,
                authorizer,
            );
            publish_application(router.merge(local_storage));
            retained
        };
        #[cfg(not(feature = "sync"))]
        publish_application(axum::Router::new());
        loop {
            let result = tokio::select! {
                () = shutdown.cancelled() => break,
                result = retry_interrupted(|| self.fetch_policy()) => result,
            };
            let next = match result {
                Ok((next, live_sql)) => {
                    #[cfg(feature = "sync")]
                    application.update_policy(next.get(&local), next.get(&accepting), &live_sql);
                    #[cfg(not(feature = "sync"))]
                    let _ = live_sql;
                    Some(next)
                }
                Err(error) => {
                    #[cfg(feature = "sync")]
                    if !authority_unreachable(&error) {
                        application.update_policy(None, None, &BTreeSet::new());
                    }
                    log::debug!("Joined Storage policy unavailable: {error}");
                    None
                }
            };
            let has_live_policy = next.is_some();
            {
                let mut current = policy.write().expect("joined policy lock is unpoisoned");
                if *current != next {
                    // Fence active streams before exposing the new policy to the authorizer.
                    fence.fence();
                    *current = next;
                    if current.is_none() {
                        server.peers().replace(None);
                    }
                    drop(current);
                    changes.send_modify(|()| {});
                }
            }
            if has_live_policy {
                let address = tokio::select! {
                    () = shutdown.cancelled() => break,
                    address = self.fetch_address() => address,
                };
                match address {
                    Ok(addr) => {
                        addresses.set_endpoint_info(addr);
                        server.peers().replace(Some(accepting));
                        let connection = tokio::select! {
                            () = shutdown.cancelled() => break,
                            result = runtime.connect_peer(accepting) => result,
                        };
                        if let Err(error) = connection {
                            log::debug!(
                                "Joined accepting endpoint connection unavailable: {error}"
                            );
                        }
                    }
                    Err(error) => {
                        log::debug!("Joined accepting endpoint address unavailable: {error}");
                    }
                }
            }
            tokio::select! {
                () = shutdown.cancelled() => break,
                () = tokio::time::sleep(Duration::from_secs(2)) => {},
            }
        }
        runtime.shutdown().await?;
        #[cfg(feature = "sync")]
        application.checkpoint_on_drop();
        Ok(())
    }

    async fn fetch_policy(
        &self,
    ) -> io::Result<(
        BTreeMap<EndpointId, DeviceReplicationPolicy>,
        BTreeSet<(ResourceOwner, Id)>,
    )> {
        let endpoint = self.key.public();
        let url = format!("{}/native/replication/policy", self.storage);
        let challenge: NativeReplicationChallengeResponse =
            json(self.client.post(format!("{url}/challenge"))).await?;
        let payload = format!(
            "storage-native-policy-v1\n{endpoint}\n{}",
            challenge.challenge
        );
        let response: NativeReplicationPolicyResponse =
            json(self.client.post(url).json(&NativeReplicationPolicyRequest {
                endpoint_id: endpoint.to_string(),
                challenge: challenge.challenge,
                signature: URL_SAFE_NO_PAD.encode(self.key.sign(payload.as_bytes()).to_bytes()),
            }))
            .await?;
        if response.device.device_id != self.device_id
            || response.device.endpoint_id != endpoint.to_string()
        {
            return Err(io::Error::other(
                "joined Storage policy does not match the retained Device",
            ));
        }
        let accepting = self.accepting_endpoint.to_string();
        let source = response
            .devices
            .iter()
            .find(|device| {
                device.endpoint_id == accepting
                    && device.device_id != self.device_id
                    && !device.device_id.is_nil()
            })
            .ok_or_else(|| io::Error::other("accepting endpoint is not an approved peer"))?;
        let mut policy = BTreeMap::new();
        for (device_id, endpoint_id) in [
            (self.device_id, endpoint),
            (source.device_id, self.accepting_endpoint),
        ] {
            let resources = response
                .resources
                .iter()
                .filter(|resource| {
                    response.selections.iter().any(|selection| {
                        selection.device_id == device_id
                            && selection.user_id == resource.user_id
                            && selection.application_id == resource.application_id
                            && selection.resource_kind == resource.resource_kind
                            && selection.resource_id == resource.resource_id
                    })
                })
                .map(|resource| ReplicaResource {
                    owner_subject: resource.user_id.to_string(),
                    application_id: resource.application_id.to_string(),
                    kind: resource.resource_kind.policy_kind().to_owned(),
                    resource_id: resource.resource_id.to_string(),
                })
                .collect();
            policy.insert(
                endpoint_id,
                DeviceReplicationPolicy {
                    device_id,
                    endpoint_id,
                    state: DeviceState::Approved,
                    admin_allowed: true,
                    resources,
                },
            );
        }
        let live_sql = response
            .resources
            .iter()
            .filter(|resource| !resource.deleted && resource.resource_kind == ResourceKind::Sql)
            .map(|resource| {
                (
                    ResourceOwner {
                        user_sub: resource.user_id.to_string(),
                        application_id: resource.application_id,
                    },
                    resource.resource_id,
                )
            })
            .collect();
        Ok((policy, live_sql))
    }

    async fn fetch_address(&self) -> io::Result<EndpointAddr> {
        let address: DeviceAddress =
            json(self.client.get(format!("{}/device", self.device))).await?;
        let addr: EndpointAddr =
            serde_json::from_str(&address.address).map_err(io::Error::other)?;
        if address.public_key != self.accepting_endpoint.to_string()
            || addr.id != self.accepting_endpoint
        {
            return Err(io::Error::other(
                "accepting endpoint address does not match the retained Device",
            ));
        }
        Ok(addr)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceAddress {
    public_key: String,
    address: String,
}

async fn retry_interrupted<T, F>(request: impl Fn() -> F) -> io::Result<T>
where
    F: Future<Output = io::Result<T>>,
{
    let result = request().await;
    if result.as_ref().is_err_and(|error| {
        error
            .get_ref()
            .and_then(|cause| cause.downcast_ref::<reqwest::Error>())
            .is_some_and(|cause| {
                !cause.is_connect()
                    && !cause.is_timeout()
                    && (cause.is_request() || cause.is_body())
            })
    }) {
        // A shutdown can interrupt an HTTP exchange. Retry once for an authoritative
        // result, with a fresh challenge for policy. Never retry an HTTP denial.
        return request().await;
    }
    result
}

async fn json<T: DeserializeOwned>(request: RequestBuilder) -> io::Result<T> {
    const MAX_BYTES: usize = 1024 * 1024;
    let mut response = request
        .timeout(Duration::from_secs(5))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(io::Error::other)?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(io::Error::other)? {
        if chunk.len() > MAX_BYTES - body.len() {
            return Err(io::Error::other(
                "joined Storage policy response exceeds size limit",
            ));
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(io::Error::other)
}

#[cfg(all(test, feature = "sync"))]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::{Client, authority_unreachable, json, retry_interrupted};

    #[tokio::test]
    async fn interrupted_authority_request_retries_but_denial_does_not() {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("test listener");
        let url = format!("http://{}", listener.local_addr().expect("test address"));
        let server = tokio::spawn(async move {
            for response in ["", "502 Bad Gateway", "403 Forbidden"] {
                let (mut socket, _) = listener.accept().await.expect("authority request");
                let mut request = [0; 1024];
                assert_ne!(socket.read(&mut request).await.expect("request bytes"), 0);
                if !response.is_empty() {
                    socket.write_all(format!("HTTP/1.1 {response}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.expect("authority response");
                }
                socket.shutdown().await.expect("close response");
            }
        });
        let client = Client::builder().no_proxy().build().expect("test client");
        let attempts = AtomicUsize::new(0);
        let request = || {
            attempts.fetch_add(1, Ordering::Relaxed);
            json::<serde_json::Value>(client.get(&url))
        };
        let error = retry_interrupted(request)
            .await
            .expect_err("gateway unavailable");
        assert!(authority_unreachable(&error));
        assert_eq!(attempts.load(Ordering::Relaxed), 2);
        let error = retry_interrupted(request)
            .await
            .expect_err("authority denied request");
        assert!(!authority_unreachable(&error));
        assert_eq!(attempts.load(Ordering::Relaxed), 3);
        server.await.expect("authority fixture completed");
    }
}

#[cfg(feature = "sync")]
fn authority_unreachable(error: &io::Error) -> bool {
    error
        .get_ref()
        .and_then(|cause| cause.downcast_ref::<reqwest::Error>())
        .is_some_and(|cause| {
            cause.is_connect()
                || cause.is_timeout()
                || matches!(
                    cause.status(),
                    Some(reqwest::StatusCode::BAD_GATEWAY | reqwest::StatusCode::GATEWAY_TIMEOUT)
                )
        })
}
