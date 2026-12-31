use std::{collections::BTreeMap, io, sync::Arc, time::Duration};

use iroh::EndpointId;
use iroh::protocol::Router as ProtocolRouter;
use iroh_chain::Server;
use ofdb_sync::StorageInvalidation;
use storage_service::{
    database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio::{
    sync::{broadcast::error::RecvError, watch},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

use crate::{
    data_protocol::{DataProtocolHandler, PeerConnections},
    database_protocol::{DatabaseProtocolHandler, PeerSync},
    device_client::DeviceClient,
    local_replication_authorizer::{Access, LocalReplicationAuthorizer, ReplicaResource},
    node::sync_group,
    node_group::NodeGroup,
    replica_readiness::ExchangeTracker,
    storage_protocol::StorageProtocolHandler,
};

pub struct StorageReplicationRuntime {
    data_handler: Arc<DataProtocolHandler>,
    network_router: ProtocolRouter,
    host: ReplicationHost,
    changes: watch::Sender<bool>,
    policy_task: Option<JoinHandle<()>>,
    peer_refresh_task: Option<JoinHandle<()>>,
    sync_task: Option<JoinHandle<()>>,
    group_task: Option<JoinHandle<()>>,
    lifetime: CancellationToken,
}

/// Starts group exchanges over the connections that Resources use.
pub struct GroupExchange {
    pub group: Arc<NodeGroup>,
    server: Server,
    connections: PeerConnections,
}

impl GroupExchange {
    pub async fn exchange(&self, peer: EndpointId) -> io::Result<()> {
        let connection = self
            .connections
            .connect(&self.server, peer, iroh_chain::DATA_ALPN)
            .await?;
        let (send, recv) = connection.open_bi().await.map_err(io::Error::other)?;
        self.group.initiate(&connection, send, recv).await
    }
}

#[derive(Clone)]
struct ReplicationHost {
    server: Server,
    authorizer: LocalReplicationAuthorizer,
    device_client: Option<DeviceClient>,
    databases: Arc<DatabaseRuntime>,
    file_systems: Arc<ScopedFileSystemRuntime<EndpointId>>,
    database: DatabaseProtocolHandler,
    file_system: StorageProtocolHandler,
}

type JobKey = (EndpointId, String, String, String, String, bool);
type AuthorizationKey = (EndpointId, String, String, String, String);

enum Job {
    Running(JoinHandle<bool>),
    TombstoneDelivered,
}

struct Configured {
    authorization_cache: BTreeMap<AuthorizationKey, bool>,
    desired: BTreeMap<JobKey, ReplicaResource>,
    /// Some decision is unknown. Configure again.
    unavailable: bool,
}

#[derive(Default)]
struct Jobs(BTreeMap<JobKey, Job>);

fn jittered(retry: Duration) -> Duration {
    let bytes = uuid::Uuid::new_v4().as_bytes()[..4]
        .try_into()
        .expect("four jitter bytes");
    let random = u64::from(u32::from_be_bytes(bytes));
    let max = u64::try_from(retry.as_millis()).expect("retry interval fits u64 milliseconds") / 2;
    retry + Duration::from_millis(random % max.max(1))
}

impl Jobs {
    async fn retain_peers(&mut self, server: &Server) {
        let removed = self
            .0
            .keys()
            .filter(|key| !server.peers().contains(key.0))
            .cloned()
            .collect::<Vec<_>>();
        for key in removed {
            if let Some(Job::Running(task)) = self.0.remove(&key) {
                task.abort();
                let _ = task.await;
            }
        }
    }

    async fn cancel(&mut self) {
        let tasks = std::mem::take(&mut self.0);
        for job in tasks.values() {
            if let Job::Running(task) = job {
                task.abort();
            }
        }
        for job in tasks.into_values() {
            if let Job::Running(task) = job {
                let _ = task.await;
            }
        }
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        for job in self.0.values() {
            if let Job::Running(task) = job {
                task.abort();
            }
        }
    }
}

impl StorageReplicationRuntime {
    #[allow(clippy::needless_pass_by_value, reason = "Only child_token() is used")]
    pub fn start(
        server: Server,
        authorizer: LocalReplicationAuthorizer,
        device_client: Option<DeviceClient>,
        databases: Arc<DatabaseRuntime>,
        file_systems: Arc<ScopedFileSystemRuntime<EndpointId>>,
        readiness: ExchangeTracker,
        cancellation_token: CancellationToken,
    ) -> Self {
        let lifetime = cancellation_token.child_token();
        let admission = crate::replication_admission::ReplicationAdmission::new(lifetime.clone());
        admission.fence();
        let peer_connections = PeerConnections::default();
        let mut database = DatabaseProtocolHandler::new(
            server.clone(),
            authorizer.clone(),
            databases.clone(),
            readiness.clone(),
            lifetime.clone(),
        );
        database.peer_connections = peer_connections.clone();
        database.admission = admission.clone();
        let mut file_system = StorageProtocolHandler::new(
            server.clone(),
            authorizer.clone(),
            file_systems.clone(),
            readiness,
            lifetime.clone(),
        );
        file_system.peer_connections = peer_connections.clone();
        file_system.admission = admission;
        file_system
            .install_passthrough_reader()
            .expect("new filesystem content-reader lock is unpoisoned");
        file_system
            .install_content_materializer()
            .expect("new filesystem content-materializer lock is unpoisoned");
        let mut handler =
            DataProtocolHandler::new(database.clone(), file_system.clone(), lifetime.clone());
        if let Some(group) = authorizer.group() {
            let group = Arc::clone(group);
            group.set_admission(database.admission.clone());
            handler = handler.with_additional_stream(move |kind, connection, send, recv| {
                let group = Arc::clone(&group);
                async move { group.accept(kind, &connection, send, recv).await }
            });
        }
        let data_handler = Arc::new(handler);
        peer_connections.set_handler(&data_handler);
        let network_router = server.router(data_handler.as_ref().clone());
        Self {
            data_handler,
            network_router,
            host: ReplicationHost {
                server,
                authorizer,
                device_client,
                databases,
                file_systems,
                database,
                file_system,
            },
            changes: watch::channel(true).0,
            policy_task: None,
            peer_refresh_task: None,
            sync_task: None,
            group_task: None,
            lifetime,
        }
    }

    #[must_use]
    pub const fn follows_group(&self) -> bool {
        self.host.authorizer.group().is_some()
    }

    pub fn data_handler(&self) -> DataProtocolHandler {
        self.data_handler.as_ref().clone()
    }

    /// Exchanges the Node group and then the Resources of its members.
    ///
    /// # Errors
    /// Returns an error if this runtime does not follow a Node group.
    pub fn start_group_sync(
        &mut self,
        shutdown: CancellationToken,
        hold_files: bool,
    ) -> io::Result<()> {
        if self.group_task.is_some() {
            return Ok(());
        }
        let group = self
            .host
            .authorizer
            .group()
            .cloned()
            .ok_or_else(|| io::Error::other("Node group is missing"))?;
        self.set_remote_policy_changes(group.subscribe());
        self.start_sync(shutdown)?;
        let exchange = GroupExchange {
            group,
            server: self.host.server.clone(),
            connections: self.host.file_system.peer_connections.clone(),
        };
        self.group_task = Some(tokio::spawn(sync_group(
            exchange,
            Arc::clone(&self.host.databases),
            Arc::clone(&self.host.file_systems),
            hold_files,
            self.lifetime.clone(),
        )));
        Ok(())
    }

    /// Install the merged IdP/Management committed-change subscription before starting.
    /// `affects_policy` tells whether a table or an index can change replication policy.
    pub fn set_policy_changes(
        &mut self,
        mut subscription: ::ofdb_sync::ChangeSubscription,
        affects_policy: impl Fn(&str) -> bool + Send + 'static,
    ) {
        if let Some(task) = self.policy_task.take() {
            task.abort();
        }
        let catalog_changes = self.changes.clone();
        let admission = self.host.database.admission.clone();
        let lifetime = self.lifetime.clone();
        // Every commit so far is covered by this fence.
        let baseline = subscription.pending();
        subscription.acknowledge(&baseline);
        admission.fence();
        catalog_changes.send_replace(true);
        self.policy_task = Some(tokio::spawn(async move {
            loop {
                let wake_changed = tokio::select! {
                    biased;
                    () = lifetime.cancelled() => break,
                    changed = subscription.changed() => changed,
                };
                if !wake_changed {
                    break;
                }
                if !policy_committed(&mut subscription, &affects_policy) {
                    continue;
                }
                admission.fence();
                catalog_changes.send_modify(|_| {});
            }
            admission.fence();
            catalog_changes.send_replace(false);
        }));
    }

    fn set_remote_policy_changes(&mut self, mut policy: watch::Receiver<()>) {
        let changes = self.changes.clone();
        let admission = self.host.database.admission.clone();
        let lifetime = self.lifetime.clone();
        self.policy_task = Some(tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = lifetime.cancelled() => break,
                    result = policy.changed() => if result.is_err() { break; },
                }
                admission.fence();
                changes.send_modify(|_| {});
            }
            admission.fence();
            changes.send_replace(false);
        }));
    }

    pub fn start_sync(&mut self, cancellation_token: CancellationToken) -> io::Result<()> {
        if self.sync_task.is_some() {
            return Ok(());
        }
        if self.policy_task.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Storage replication requires set_policy_changes before start_background_tasks; remote Management needs an explicit notification bridge",
            ));
        }
        let lifetime = self.lifetime.clone();
        let host = self.host.clone();
        let change_sender = self.changes.clone();
        self.peer_refresh_task = host.device_client.clone().map(|device_client| {
            let server = host.server.clone();
            let lifetime = lifetime.clone();
            tokio::spawn(async move {
                refresh_device_peers(server, device_client, lifetime).await;
            })
        });
        let mut changes = self.changes.subscribe();
        let mut databases = host.databases.catalog_changes();
        let mut filesystems = host.file_systems.catalog_changes();
        let mut selections = host.databases.selections().changes();
        let mut peers = host.server.peers().subscribe_changes();
        self.sync_task = Some(tokio::spawn(async move {
            let admission = host.database.admission.clone();
            let mut jobs = Jobs::default();
            let mut retry = Duration::from_millis(250);
            let mut authorization_cache = BTreeMap::new();
            loop {
                if selections.has_changed().unwrap_or(false) {
                    let _ = selections.borrow_and_update();
                    admission.fence();
                    change_sender.send_modify(|_| {});
                }
                if changes.has_changed().unwrap_or(true) {
                    jobs.cancel().await;
                    authorization_cache.clear();
                    let _ = changes.borrow_and_update();
                }
                if !*changes.borrow() {
                    jobs.cancel().await;
                    return;
                }
                let generation = admission.generation();
                let mut configure = Box::pin(host.configure(authorization_cache.clone()));
                let mut invalidated = false;
                let mut should_exit_outer = false;
                let configured = loop {
                    let mut should_break = false;
                    tokio::select! {
                        () = lifetime.cancelled() => { jobs.cancel().await; should_exit_outer = true; should_break = true; },
                        () = cancellation_token.cancelled() => { lifetime.cancel(); jobs.cancel().await; should_exit_outer = true; should_break = true; },
                        result = changes.changed() => {
                            jobs.cancel().await;
                            authorization_cache.clear();
                            let result: Result<(), _> = result;
                            if result.is_err() || !*changes.borrow() { should_exit_outer = true; should_break = true; }
                            invalidated = true;
                        }
                        result = peers.changed() => {
                            let result: Result<(), _> = result;
                            if result.is_err() { jobs.cancel().await; should_exit_outer = true; should_break = true; }
                            authorization_cache.clear();
                            jobs.retain_peers(&host.server).await;
                            invalidated = true;
                        }
                        result = &mut configure => break result,
                    }
                    if should_break {
                        break Err(std::io::Error::other("cancelled"));
                    }
                };
                if should_exit_outer {
                    return;
                }
                // Policy writes fence sessions immediately but never interrupt their own
                // cleanup pass. Only a pass from the current generation may admit jobs.
                if invalidated || generation != admission.generation() {
                    continue;
                }
                let failed = configured
                    .as_ref()
                    .map_or(true, |configured| configured.unavailable);
                match configured {
                    Err(error) => {
                        log::warn!("Storage replication configuration pending: {error}");
                        admission.fence();
                        jobs.cancel().await;
                    }
                    Ok(Configured {
                        authorization_cache: updated_cache,
                        desired,
                        unavailable,
                    }) => {
                        authorization_cache = updated_cache;
                        if !admission.open(generation) {
                            continue;
                        }
                        host.configure_jobs(&mut jobs, desired).await;
                        if !unavailable {
                            retry = Duration::from_millis(250);
                        }
                    }
                }
                let mut should_exit = false;
                tokio::select! {
                    () = lifetime.cancelled() => { jobs.cancel().await; should_exit = true; },
                    () = cancellation_token.cancelled() => { lifetime.cancel(); jobs.cancel().await; should_exit = true; },
                    result = changes.changed() => {
                        jobs.cancel().await;
                        authorization_cache.clear();
                        let result: Result<(), _> = result;
                        if result.is_err() || !*changes.borrow() { should_exit = true; }
                    }
                    result = peers.changed() => {
                        let result: Result<(), _> = result;
                        if result.is_err() { jobs.cancel().await; should_exit = true; }
                        authorization_cache.clear();
                        jobs.retain_peers(&host.server).await;
                    }
                    _ = databases.changed() => {}
                    _ = selections.changed() => {
                        admission.fence();
                        authorization_cache.clear();
                        change_sender.send_modify(|_| {});
                    }
                    _ = filesystems.changed() => {}
                    () = tokio::time::sleep(jittered(retry)), if failed => {
                        retry = (retry * 2).min(Duration::from_secs(30));
                    }
                }
                if should_exit {
                    return;
                }
                tokio::select! {
                    () = lifetime.cancelled() => { jobs.cancel().await; return; },
                    () = cancellation_token.cancelled() => { lifetime.cancel(); jobs.cancel().await; return; },
                    () = tokio::time::sleep(Duration::from_millis(50)) => {}
                }
                let _ = databases.borrow_and_update();
                let _ = filesystems.borrow_and_update();
            }
        }));
        Ok(())
    }

    pub async fn shutdown(mut self) -> io::Result<()> {
        self.lifetime.cancel();
        self.changes.send_replace(false);
        if let Some(task) = self.policy_task.take() {
            task.abort();
            let _ = task.await;
        }
        if let Some(task) = self.peer_refresh_task.take() {
            task.abort();
            let _ = task.await;
        }
        if let Some(task) = self.group_task.take() {
            let _ = task.await;
        }
        if let Some(task) = self.sync_task.take() {
            match task.await {
                Ok(()) => {}
                Err(error) if error.is_cancelled() => {}
                Err(error) => return Err(io::Error::other(error)),
            }
        }
        self.network_router
            .shutdown()
            .await
            .map_err(io::Error::other)?;
        self.host.server.close().await;
        Ok(())
    }
}

/// Consumes the pending commits, and tells whether one of them can change policy.
fn policy_committed(
    subscription: &mut ::ofdb_sync::ChangeSubscription,
    affects_policy: impl Fn(&str) -> bool,
) -> bool {
    let work = subscription.pending();
    subscription.acknowledge(&work);
    work.invalidations()
        .iter()
        .any(|invalidation| match invalidation {
            StorageInvalidation::All => true,
            StorageInvalidation::Table(table) | StorageInvalidation::Key { table, .. } => {
                affects_policy(table)
            }
        })
}

async fn refresh_device_peers(
    server: Server,
    device_client: DeviceClient,
    lifetime: CancellationToken,
) {
    let peers = server.peers();
    let local = server.endpoint().id();
    let mut retry = Duration::from_secs(30);
    loop {
        match device_client.devices().await {
            Ok(devices) => {
                peers.replace(
                    devices
                        .into_iter()
                        .filter_map(|device| device.public_key.parse::<EndpointId>().ok())
                        .filter(|endpoint| *endpoint != local),
                );
                retry = Duration::from_secs(30);
            }
            Err(error) => {
                log::debug!("Storage Device inventory refresh pending: {error}");
                retry = (retry * 2).min(Duration::from_secs(30));
            }
        }
        tokio::select! {
            () = lifetime.cancelled() => return,
            () = tokio::time::sleep(retry) => {}
        }
    }
}

impl ReplicationHost {
    async fn configure(
        &self,
        mut authorization_cache: BTreeMap<AuthorizationKey, bool>,
    ) -> io::Result<Configured> {
        let local = self.server.endpoint().id();

        let selected = self
            .authorizer
            .replica_resources(local)
            .await
            .map_err(io::Error::other)?;
        if self.authorizer.group().is_none() {
            for kind in ["sql", "kv"] {
                let copies = selected
                    .iter()
                    .filter(|resource| resource.kind == kind)
                    .filter_map(|resource| {
                        Some((
                            resource.owner_subject.clone(),
                            resource.application_id.parse().ok()?,
                            resource.resource_id.parse().ok()?,
                        ))
                    })
                    .collect::<Vec<_>>();
                if kind == "sql" {
                    self.databases.reconcile_selected_copies(&copies).await?;
                } else {
                    self.databases.reconcile_kv_selected_copies(&copies).await?;
                }
            }
            let filesystems = selected
                .iter()
                .filter(|resource| resource.kind == "filesystem")
                .filter_map(|resource| {
                    Some((
                        resource.owner_subject.clone(),
                        resource.application_id.parse().ok()?,
                        file_system::FileSystemId::parse(&resource.resource_id).ok()?,
                    ))
                })
                .collect::<Vec<_>>();
            self.file_systems
                .remove_unselected_projected_resources(&filesystems)
                .await
                .map_err(io::Error::other)?;
        }
        let mut desired = BTreeMap::new();
        let mut unavailable = false;
        let mut authorization_keys = std::collections::BTreeSet::new();
        for peer in self.server.peers().ids() {
            if peer == local {
                continue;
            }
            for resource in &selected {
                let key = (
                    peer,
                    resource.owner_subject.clone(),
                    resource.application_id.clone(),
                    resource.kind.clone(),
                    resource.resource_id.clone(),
                );
                authorization_keys.insert(key.clone());
                let authorized = if let Some(authorized) = authorization_cache.get(&key) {
                    *authorized
                } else {
                    match self.authorizer.authorize(local, peer, resource).await {
                        Access::Unavailable => {
                            unavailable = true;
                            false
                        }
                        access => {
                            let authorized = access == Access::Granted;
                            authorization_cache.insert(key, authorized);
                            authorized
                        }
                    }
                };
                if !authorized {
                    continue;
                }
                let scope = ResourceScope(resource);
                let deleted = match resource.kind.as_str() {
                    "sql" => self.databases.is_tombstoned(
                        &scope,
                        resource.resource_id.parse().map_err(io::Error::other)?,
                    )?,
                    "kv" => self.databases.is_kv_tombstoned(
                        &scope,
                        resource.resource_id.parse().map_err(io::Error::other)?,
                    )?,
                    "filesystem" => self
                        .file_systems
                        .is_tombstoned(
                            &scope,
                            file_system::FileSystemId::parse(&resource.resource_id)
                                .map_err(io::Error::other)?,
                        )
                        .await
                        .map_err(io::Error::other)?,
                    _ => continue,
                };
                if resource.kind == "filesystem"
                    && !deleted
                    && local.to_string() >= peer.to_string()
                {
                    continue;
                }
                let key = (
                    peer,
                    resource.owner_subject.clone(),
                    resource.application_id.clone(),
                    resource.kind.clone(),
                    resource.resource_id.clone(),
                    deleted,
                );
                desired.insert(key, resource.clone());
            }
        }
        authorization_cache.retain(|key, _| authorization_keys.contains(key));
        Ok(Configured {
            authorization_cache,
            desired,
            unavailable,
        })
    }

    async fn configure_jobs(&self, jobs: &mut Jobs, desired: BTreeMap<JobKey, ReplicaResource>) {
        let obsolete = jobs
            .0
            .keys()
            .filter(|key| !desired.contains_key(*key))
            .cloned()
            .collect::<Vec<_>>();
        for key in obsolete {
            if let Some(Job::Running(task)) = jobs.0.remove(&key) {
                task.abort();
                let _ = task.await;
            }
        }
        for (key, resource) in desired {
            match jobs.0.get(&key) {
                Some(Job::TombstoneDelivered) => continue,
                Some(Job::Running(task)) if !task.is_finished() => continue,
                _ => {}
            }
            if let Some(Job::Running(task)) = jobs.0.remove(&key)
                && matches!(task.await, Ok(true))
                && key.5
            {
                jobs.0.insert(key, Job::TombstoneDelivered);
                continue;
            }
            let host = self.clone();
            let peer = key.0;
            let deleted = key.5;
            let task = tokio::spawn(async move {
                let admission = host.database.admission.clone();
                admission
                    .run(
                        &host.server,
                        peer,
                        Box::pin(host.run_resource(peer, resource, deleted)),
                    )
                    .await
                    .unwrap_or(false)
            });
            jobs.0.insert(key, Job::Running(task));
        }
    }

    async fn run_resource(
        &self,
        peer: EndpointId,
        resource: ReplicaResource,
        deleted: bool,
    ) -> bool {
        let delivery = deleted.then(|| {
            serde_json::to_string(&(
                self.server.endpoint().id(),
                peer,
                &resource.owner_subject,
                &resource.application_id,
                &resource.kind,
                &resource.resource_id,
            ))
            .expect("tombstone delivery identity serializes")
        });
        let mut retry = Duration::from_millis(250);
        if let Some(delivery) = &delivery {
            loop {
                match self.databases.tombstone_delivered(delivery).await {
                    Ok(true) => return true,
                    Ok(false) => break,
                    Err(error) => log::warn!("Storage tombstone receipt lookup pending: {error}"),
                }
                tokio::time::sleep(jittered(retry)).await;
                retry = (retry * 2).min(Duration::from_secs(30));
            }
        }
        let database = crate::database_protocol::descriptor(&resource);
        let mut subscription = database
            .as_ref()
            .filter(|_| !deleted)
            .and_then(|descriptor| self.database.wake_changes(descriptor).ok().flatten());
        retry = Duration::from_millis(250);
        let mut file_changes = None;
        loop {
            let result = if let Some(descriptor) = &database {
                match self
                    .database
                    .synchronize_peer(peer, descriptor.clone())
                    .await
                {
                    Ok(PeerSync::Advanced) => {
                        retry = Duration::from_millis(250);
                        continue;
                    }
                    Ok(PeerSync::Stalled) => {
                        tokio::time::sleep(jittered(retry)).await;
                        retry = (retry * 2).min(Duration::from_secs(30));
                        continue;
                    }
                    result => result.map(|_| ()),
                }
            } else if resource.kind == "filesystem" {
                self.file_system
                    .synchronize_peer(
                        peer,
                        crate::storage_protocol::descriptor(&resource),
                        &mut file_changes,
                    )
                    .await
            } else {
                return false;
            };
            if result.is_ok()
                && let Some(delivery) = &delivery
            {
                retry = Duration::from_millis(250);
                loop {
                    match self
                        .databases
                        .acknowledge_tombstone_delivery(delivery)
                        .await
                    {
                        Ok(()) => return true,
                        Err(error) => {
                            log::warn!("Storage tombstone receipt commit pending: {error}");
                        }
                    }
                    tokio::time::sleep(jittered(retry)).await;
                    retry = (retry * 2).min(Duration::from_secs(30));
                }
            }
            if result.is_ok()
                && let Some(changes) = subscription.as_mut()
            {
                if !changes.changed().await {
                    return false;
                }
                retry = Duration::from_millis(250);
                continue;
            }
            if let Err(error) = result {
                log::debug!(
                    "Storage {} sync with {peer} pending: {error}",
                    resource.kind
                );
                // Park until local data changes. Policy and Selection changes restart the job.
                if resource.kind != "sql" && crate::sync_limits::is_terminal(&error) {
                    if let Some(changes) = subscription.as_mut() {
                        if !changes.changed().await {
                            return false;
                        }
                    } else if let Some(changes) = file_changes.as_mut() {
                        if matches!(changes.recv().await, Err(RecvError::Closed)) {
                            return false;
                        }
                    } else {
                        core::future::pending::<()>().await;
                    }
                    retry = Duration::from_millis(250);
                    continue;
                }
            }
            tokio::time::sleep(jittered(retry)).await;
            retry = (retry * 2).min(Duration::from_secs(30));
        }
    }
}

struct ResourceScope<'a>(&'a ReplicaResource);

impl of_model::storage::namespace::StorageNamespace for ResourceScope<'_> {
    fn user_sub(&self) -> &str {
        &self.0.owner_subject
    }
    fn application_id(&self) -> of_model::id::Id {
        self.0
            .application_id
            .parse()
            .expect("authorizer validates application IDs")
    }
}

impl Drop for StorageReplicationRuntime {
    fn drop(&mut self) {
        self.lifetime.cancel();
        if let Some(task) = &self.policy_task {
            task.abort();
        }
        if let Some(task) = &self.peer_refresh_task {
            task.abort();
        }
        for task in [&self.sync_task, &self.group_task].into_iter().flatten() {
            task.abort();
        }
    }
}
