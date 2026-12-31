use std::{
    fmt, io,
    pin::Pin,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

use file_system::resource::FileSystemId;
use iroh::EndpointId;
use of_model::{
    device::contract::device_state::DeviceState,
    id::Id,
    storage::{
        database_resource::DatabaseId, namespace::StorageNamespace, resource_catalog::ResourceKind,
    },
};
use storage_service::{
    database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};

use crate::device_client::{DeviceClient, DeviceIdentityFailure};

/// The outcome of one authorization check. Only `Denied` is terminal for replication.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Granted,
    Denied,
    /// The policy cannot be read now. Retry.
    Unavailable,
}

impl Access {
    pub fn require(self, resource: &str) -> io::Result<()> {
        let (kind, reason) = match self {
            Self::Granted => return Ok(()),
            Self::Denied => (io::ErrorKind::PermissionDenied, "is not authorized"),
            Self::Unavailable => (io::ErrorKind::Interrupted, "authorization is unavailable"),
        };
        Err(io::Error::new(kind, format!("{resource} {reason}")))
    }
}

/// Remembers that one session lost its policy. Lower layers report every refused check as denied,
/// so the session owner restores the retryable kind, and the session sends no denial to its peer.
#[derive(Clone, Default)]
pub struct SessionAccess(Arc<AtomicBool>);

impl SessionAccess {
    pub fn record(&self, access: Access) -> Access {
        if access == Access::Unavailable {
            self.0.store(true, Ordering::Release);
        }
        if self.0.load(Ordering::Acquire) {
            Access::Unavailable
        } else {
            access
        }
    }

    pub fn classify<T>(&self, result: io::Result<T>) -> io::Result<T> {
        result.map_err(|error| {
            if self.0.load(Ordering::Acquire) {
                io::Error::new(io::ErrorKind::Interrupted, error)
            } else {
                error
            }
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PolicyError {
    Denied,
    Unavailable(String),
}

impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Denied => f.write_str("Device replication policy denied"),
            Self::Unavailable(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for PolicyError {}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Serialize, serde::Deserialize)]
pub struct ReplicaResource {
    pub owner_subject: String,
    pub application_id: String,
    pub kind: String,
    pub resource_id: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceReplicationPolicy {
    pub device_id: Id,
    pub endpoint_id: EndpointId,
    pub state: DeviceState,
    pub admin_allowed: bool,
    pub resources: Vec<ReplicaResource>,
}

type ResolvePolicy = Arc<
    dyn Fn(
            EndpointId,
        )
            -> Pin<Box<dyn Future<Output = Result<DeviceReplicationPolicy, PolicyError>> + Send>>
        + Send
        + Sync,
>;

#[derive(Clone)]
pub struct LocalReplicationAuthorizer {
    source: Source,
}

#[derive(Clone)]
enum Source {
    Selection(ResolvePolicy),
    Group(Arc<crate::node::NodeGroup>),
}

impl LocalReplicationAuthorizer {
    pub const fn from_group(group: Arc<crate::node::NodeGroup>) -> Self {
        Self {
            source: Source::Group(group),
        }
    }

    pub const fn group(&self) -> Option<&Arc<crate::node::NodeGroup>> {
        match &self.source {
            Source::Group(group) => Some(group),
            Source::Selection(_) => None,
        }
    }

    #[allow(
        clippy::needless_pass_by_value,
        reason = "Downgraded to Weak immediately"
    )]
    pub fn from_storage(
        device_client: DeviceClient,
        databases: Arc<DatabaseRuntime>,
        file_systems: Arc<ScopedFileSystemRuntime<EndpointId>>,
    ) -> Self {
        // The filesystem's Passthrough reader captures this authorizer.
        let file_systems = Arc::downgrade(&file_systems);
        Self::new(move |endpoint| {
            let device_client = device_client.clone();
            let databases = Arc::clone(&databases);
            let file_systems = Weak::clone(&file_systems);
            async move {
                let identity = device_client.endpoint_identity(endpoint).await.map_err(
                    |failure| match failure {
                        DeviceIdentityFailure::NotFound | DeviceIdentityFailure::Forbidden => {
                            PolicyError::Denied
                        }
                        DeviceIdentityFailure::Unavailable => PolicyError::Unavailable(
                            "approved Device configuration is unavailable".to_owned(),
                        ),
                    },
                )?;
                let selections = databases
                    .selections()
                    .list_device(identity.device_id)
                    .map_err(|_| {
                        PolicyError::Unavailable(
                            "Storage Selection catalog is unavailable".to_owned(),
                        )
                    })?;
                let mut resources = Vec::with_capacity(selections.len());
                for selection in selections {
                    let scope = ResourceNamespace {
                        user_id: selection.user_id.to_string(),
                        application_id: selection.application_id,
                    };
                    let file_systems = file_systems.upgrade().ok_or_else(|| {
                        PolicyError::Unavailable(
                            "Storage filesystem runtime is unavailable".to_owned(),
                        )
                    })?;
                    if replica_catalog_state(
                        &databases,
                        &file_systems,
                        &scope,
                        selection.resource_kind,
                        selection.resource_id,
                    )
                    .await
                    .map_err(PolicyError::Unavailable)?
                    .is_some()
                    {
                        resources.push(ReplicaResource {
                            owner_subject: scope.user_id,
                            application_id: selection.application_id.to_string(),
                            kind: selection.resource_kind.policy_kind().to_owned(),
                            resource_id: selection.resource_id.to_string(),
                        });
                    }
                }
                Ok(DeviceReplicationPolicy {
                    device_id: identity.device_id,
                    endpoint_id: endpoint,
                    state: DeviceState::Approved,
                    admin_allowed: identity.admin_allowed,
                    resources,
                })
            }
        })
    }

    pub fn new<F, U>(resolve: F) -> Self
    where
        F: Fn(EndpointId) -> U + Send + Sync + 'static,
        U: Future<Output = Result<DeviceReplicationPolicy, PolicyError>> + Send + 'static,
    {
        Self {
            source: Source::Selection(Arc::new(move |endpoint| Box::pin(resolve(endpoint)))),
        }
    }

    pub async fn replica_resources(
        &self,
        endpoint: EndpointId,
    ) -> Result<Vec<ReplicaResource>, PolicyError> {
        if let Some(group) = self.group() {
            return Ok(group.resources().await);
        }
        Ok(self
            .policy(endpoint)
            .await?
            .resources
            .into_iter()
            .filter(valid_resource)
            .collect())
    }

    pub async fn authorize(
        &self,
        local: EndpointId,
        remote: EndpointId,
        resource: &ReplicaResource,
    ) -> Access {
        if local == remote || !valid_resource(resource) {
            return Access::Denied;
        }
        if let Some(group) = self.group() {
            return group.access(local, remote, resource).await;
        }
        let (local_policy, remote_policy) =
            match (self.policy(local).await, self.policy(remote).await) {
                (Ok(local_policy), Ok(remote_policy)) => (local_policy, remote_policy),
                (Err(PolicyError::Denied), _) | (_, Err(PolicyError::Denied)) => {
                    return Access::Denied;
                }
                _ => return Access::Unavailable,
            };
        let allowed = local_policy.device_id != remote_policy.device_id
            && [&local_policy, &remote_policy].into_iter().all(|policy| {
                policy.resources.iter().any(|candidate| {
                    candidate.owner_subject == resource.owner_subject
                        && candidate.application_id == resource.application_id
                        && candidate.kind == resource.kind
                        && candidate.resource_id == resource.resource_id
                })
            });
        if allowed {
            Access::Granted
        } else {
            Access::Denied
        }
    }

    async fn policy(&self, endpoint: EndpointId) -> Result<DeviceReplicationPolicy, PolicyError> {
        let Source::Selection(resolve) = &self.source else {
            return Err(PolicyError::Denied);
        };
        let policy = resolve(endpoint).await?;
        if policy.endpoint_id != endpoint
            || policy.device_id.is_nil()
            || policy.state != DeviceState::Approved
            || !policy.admin_allowed
        {
            return Err(PolicyError::Denied);
        }
        Ok(policy)
    }
}

pub async fn replica_catalog_state(
    databases: &DatabaseRuntime,
    file_systems: &ScopedFileSystemRuntime<EndpointId>,
    scope: &(impl StorageNamespace + Sync),
    kind: ResourceKind,
    id: DatabaseId,
) -> Result<Option<bool>, String> {
    let map_error = |error: io::Error| error.to_string();
    let deleted = match kind {
        ResourceKind::Sql => {
            if databases.get(scope, id).map_err(map_error)?.is_some() {
                return Ok(Some(false));
            }
            databases.is_tombstoned(scope, id).map_err(map_error)?
        }
        ResourceKind::Kv => {
            if databases.get_kv(scope, id).map_err(map_error)?.is_some() {
                return Ok(Some(false));
            }
            databases.is_kv_tombstoned(scope, id).map_err(map_error)?
        }
        ResourceKind::FileSystem => {
            let id = FileSystemId::parse(&id.to_string()).map_err(|error| error.to_string())?;
            if file_systems
                .list_registered_resources(scope)
                .await?
                .iter()
                .any(|resource| resource.id == id)
            {
                return Ok(Some(false));
            }
            file_systems.is_tombstoned(scope, id).await?
        }
    };
    Ok(deleted.then_some(true))
}

struct ResourceNamespace {
    user_id: String,
    application_id: Id,
}

impl StorageNamespace for ResourceNamespace {
    fn user_sub(&self) -> &str {
        &self.user_id
    }

    fn application_id(&self) -> Id {
        self.application_id
    }
}

pub fn valid_resource(resource: &ReplicaResource) -> bool {
    matches!(resource.kind.as_str(), "sql" | "kv" | "filesystem")
        && [
            &resource.owner_subject,
            &resource.application_id,
            &resource.resource_id,
        ]
        .into_iter()
        .all(|id| id.parse::<Id>().is_ok_and(|id| !id.is_nil()))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use of_model::{device::contract::device_state::DeviceState, id::Id};

    use super::{
        Access, DeviceReplicationPolicy, LocalReplicationAuthorizer, PolicyError, ReplicaResource,
        SessionAccess,
    };

    fn resource(kind: &str) -> ReplicaResource {
        ReplicaResource {
            owner_subject: Id::now_v7().to_string(),
            application_id: Id::now_v7().to_string(),
            kind: kind.into(),
            resource_id: Id::now_v7().to_string(),
        }
    }

    fn policy(endpoint_id: iroh::EndpointId, resource: ReplicaResource) -> DeviceReplicationPolicy {
        DeviceReplicationPolicy {
            device_id: Id::now_v7(),
            endpoint_id,
            state: DeviceState::Approved,
            admin_allowed: true,
            resources: vec![resource],
        }
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "Guard dropped before await in outer scope"
    )]
    #[tokio::test]
    async fn learned_device_denial_and_failed_policy_check_fail_closed() {
        let local = iroh::SecretKey::generate().public();
        let remote = iroh::SecretKey::generate().public();
        let replica = resource("sql");
        let policies = Arc::new(Mutex::new([
            policy(local, replica.clone()),
            policy(remote, replica.clone()),
        ]));
        let current = policies.clone();
        let authorizer = LocalReplicationAuthorizer::new(move |endpoint| {
            let policy =
                current.lock().expect("policy lock")[usize::from(endpoint == remote)].clone();
            async move { Ok(policy) }
        });

        assert_eq!(
            authorizer.authorize(local, remote, &replica).await,
            Access::Granted
        );
        for peer in 0..2 {
            let baseline = policies.lock().expect("policy lock").clone();
            for denial in 0..5 {
                *policies.lock().expect("policy lock") = baseline.clone();
                {
                    #[allow(
                        clippy::significant_drop_tightening,
                        reason = "Guard dropped before await in outer scope"
                    )]
                    let mut current = policies.lock().expect("policy lock");
                    let policy = &mut current[peer];
                    match denial {
                        0 => policy.state = DeviceState::Revoked,
                        1 => policy.resources.clear(),
                        2 => policy.admin_allowed = false,
                        3 => policy.endpoint_id = iroh::SecretKey::generate().public(),
                        _ => policy.device_id = Id::nil(),
                    }
                }
                assert_eq!(
                    authorizer.authorize(local, remote, &replica).await,
                    Access::Denied,
                    "peer {peer}, denial {denial}"
                );
            }
        }

        let failed = LocalReplicationAuthorizer::new(|_| async {
            Err(PolicyError::Unavailable("Device policy unavailable".into()))
        });
        assert_eq!(
            failed.authorize(local, remote, &replica).await,
            Access::Unavailable,
            "a failed lookup is not a denial"
        );
        failed.replica_resources(local).await.unwrap_err();
    }

    #[tokio::test]
    async fn authorization_matches_exact_storage_resource_identity_on_both_devices() {
        let local = iroh::SecretKey::generate().public();
        let remote = iroh::SecretKey::generate().public();
        let replica = resource("sql");
        let candidate = replica.clone();
        let authorizer = LocalReplicationAuthorizer::new(move |endpoint| {
            let resource = candidate.clone();
            async move { Ok(policy(endpoint, resource)) }
        });

        assert_eq!(
            authorizer.authorize(local, remote, &replica).await,
            Access::Granted
        );
        for forged in [
            ReplicaResource {
                owner_subject: Id::now_v7().to_string(),
                ..replica.clone()
            },
            ReplicaResource {
                application_id: Id::now_v7().to_string(),
                ..replica.clone()
            },
            ReplicaResource {
                kind: "filesystem".into(),
                ..replica.clone()
            },
            ReplicaResource {
                resource_id: Id::now_v7().to_string(),
                ..replica.clone()
            },
        ] {
            assert_eq!(
                authorizer.authorize(local, remote, &forged).await,
                Access::Denied
            );
        }
        assert_eq!(
            authorizer.authorize(local, local, &replica).await,
            Access::Denied
        );
    }

    #[test]
    fn a_session_that_lost_its_policy_stays_retryable() {
        let session = SessionAccess::default();
        assert_eq!(session.record(Access::Granted), Access::Granted);
        assert_eq!(session.record(Access::Unavailable), Access::Unavailable);
        // The session sends no denial to its peer after it lost its policy.
        assert_eq!(session.record(Access::Denied), Access::Unavailable);
        let error = session
            .classify::<()>(Err(std::io::ErrorKind::PermissionDenied.into()))
            .expect_err("classified failure");
        assert!(!crate::sync_limits::is_terminal(&error));
    }
}
