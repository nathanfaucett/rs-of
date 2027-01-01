use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    net::SocketAddr,
    path::Path,
    sync::{Arc, OnceLock, atomic::AtomicBool},
    time::Duration,
};

use db::{
    DatabaseTransport,
    device_group::{Data, Group},
};
use file_system::{ContentChanges, FileSystemId, Residency};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, SecretKey,
    address_lookup::MemoryLookup,
    endpoint::{Connection, RecvStream, SendStream, presets},
};
use iroh_chain::{AllowlistHook, AlpnAllowlist, EndpointIdStore, Server};
use ofdb_sql::{Database, SessionConfig, SyncRole, SyncTransport};
use serde::Deserialize;
use storage_service::{
    ResourceOwner, database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio::{
    sync::{Mutex, watch},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

use crate::{
    ExchangeTracker, NodeStores,
    local_replication_authorizer::{
        Access, LocalReplicationAuthorizer, ReplicaResource, valid_resource,
    },
    replication_admission::ReplicationAdmission,
    replication_runtime::StorageReplicationRuntime,
    resources::ResourceStore,
    services,
};

const GROUP_STREAM: u8 = 3;
const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Deserialize)]
struct Network {
    bind: SocketAddr,
    peers: BTreeMap<EndpointId, SocketAddr>,
}

struct State {
    database: Database,
    group: Group,
    ready: BTreeMap<EndpointId, usize>,
    resources: BTreeSet<ReplicaResource>,
}

pub struct NodeGroup {
    local: EndpointId,
    state: Mutex<State>,
    changes: watch::Sender<()>,
    admission: OnceLock<ReplicationAdmission>,
}

impl NodeGroup {
    pub fn set_admission(&self, admission: ReplicationAdmission) {
        assert!(self.admission.set(admission).is_ok());
    }

    pub async fn ready(&self, connection: &Connection) -> bool {
        self.state.lock().await.ready.get(&connection.remote_id()) == Some(&connection.stable_id())
    }

    pub async fn resources(&self) -> Vec<ReplicaResource> {
        self.state.lock().await.resources.iter().cloned().collect()
    }

    pub async fn access(
        &self,
        local: EndpointId,
        peer: EndpointId,
        resource: &ReplicaResource,
    ) -> Access {
        let state = self.state.lock().await;
        if local == self.local
            && state.ready.contains_key(&peer)
            && state.resources.contains(resource)
            && self.allowed(&state.group, peer)
        {
            Access::Granted
        } else {
            Access::Denied
        }
    }

    async fn update_peers(&self, network: &Network, peers: &EndpointIdStore) {
        let state = self.state.lock().await;
        peers.replace(
            network
                .peers
                .keys()
                .copied()
                .filter(|id| self.allowed(&state.group, *id)),
        );
    }

    fn allowed(&self, group: &Group, peer: EndpointId) -> bool {
        group.permits(&peer.to_string(), &self.local.to_string(), Data::Service)
    }

    fn check(&self, group: &Group, peer: EndpointId) -> io::Result<()> {
        if self.allowed(group, peer) {
            Ok(())
        } else {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    }

    async fn refresh(
        &self,
        db: &DatabaseRuntime,
        files: &ScopedFileSystemRuntime<EndpointId>,
    ) -> io::Result<()> {
        let mut inventory = BTreeSet::new();
        for (kind, items) in [
            ("sql", db.catalog().identities().await?),
            ("kv", db.catalog().kv().identities().await?),
            ("filesystem", files.identities().await?),
        ] {
            for (owner, id) in items {
                inventory.insert(ReplicaResource {
                    owner_subject: owner.user_sub,
                    application_id: owner.application_id.to_string(),
                    kind: kind.into(),
                    resource_id: id.to_string(),
                });
            }
        }
        let mut state = self.state.lock().await;
        if !inventory.is_subset(&state.resources) {
            state.resources.extend(inventory);
            drop(state);
            self.changes.send_replace(());
        }
        Ok(())
    }

    async fn reconcile(
        &self,
        peer: EndpointId,
        wire: &mut DatabaseTransport,
        role: SyncRole,
    ) -> io::Result<()> {
        let state = self.state.lock().await;
        self.check(&state.group, peer)?;
        let revision = state
            .database
            .history_revision()
            .await
            .map_err(io::Error::other)?;
        drop(state);
        wire.send(revision.to_vec()).await?;
        let other = wire.receive().await?;
        if other == revision {
            return Ok(());
        }
        let state = self.state.lock().await;
        self.check(&state.group, peer)?;
        let snapshot = state
            .database
            .pin_history()
            .await
            .map_err(io::Error::other)?
            .into_memory_database()
            .await
            .map_err(io::Error::other)?;
        drop(state);
        let remote = Database::in_memory();
        // Keep both original histories available to validate immutable keys and retained removals.
        let passes = match role {
            SyncRole::Initiator => [&snapshot, &remote],
            SyncRole::Responder => [&remote, &snapshot],
        };
        for database in passes {
            database
                .history_session()
                .exchange(wire, &SessionConfig::default(), role, || async {
                    let state = self.state.lock().await;
                    self.check(&state.group, peer)
                        .map_err(|error| error.to_string())
                })
                .await
                .map_err(io::Error::other)?;
        }
        if remote.history_revision().await.map_err(io::Error::other)? != other.as_slice() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut state = self.state.lock().await;
        self.check(&state.group, peer)?;
        if state
            .database
            .history_revision()
            .await
            .map_err(io::Error::other)?
            == remote.history_revision().await.map_err(io::Error::other)?
        {
            return Ok(());
        }
        let candidate = Group::stage(&state.database, &remote)
            .await
            .map_err(io::Error::other)?;
        let next = Group::read(&candidate).await.map_err(io::Error::other)?;
        let units = candidate.export_history().await.map_err(io::Error::other)?;
        self.admission
            .get()
            .expect("runtime installed admission")
            .fence();
        state.ready.retain(|id, _| self.allowed(&next, *id));
        let result = state.database.import_history(units).await;
        self.changes.send_replace(());
        result.map_err(io::Error::other)?;
        state.group = next;
        self.check(&state.group, peer)
    }

    async fn inventory(&self, peer: EndpointId) -> io::Result<Vec<u8>> {
        let state = self.state.lock().await;
        self.check(&state.group, peer)?;
        postcard::to_allocvec(&state.resources).map_err(io::Error::other)
    }

    async fn admit(&self, connection: &Connection, bytes: &[u8]) -> io::Result<()> {
        let peer = connection.remote_id();
        let resources: BTreeSet<ReplicaResource> =
            postcard::from_bytes(bytes).map_err(io::Error::other)?;
        if !resources.iter().all(valid_resource) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut state = self.state.lock().await;
        self.check(&state.group, peer)?;
        if state.ready.insert(peer, connection.stable_id()) != Some(connection.stable_id())
            || !resources.is_subset(&state.resources)
        {
            state.resources.extend(resources);
            drop(state);
            self.changes.send_replace(());
        }
        Ok(())
    }

    pub async fn accept(
        &self,
        kind: u8,
        connection: &Connection,
        send: SendStream,
        recv: RecvStream,
    ) -> io::Result<()> {
        let peer = connection.remote_id();
        if kind != GROUP_STREAM {
            return Err(io::ErrorKind::InvalidData.into());
        }
        tokio::time::timeout(TIMEOUT, async {
            let mut wire = DatabaseTransport::new(send, recv);
            self.reconcile(peer, &mut wire, SyncRole::Responder).await?;
            let resources = wire.receive().await?;
            wire.send(self.inventory(peer).await?).await?;
            self.admit(connection, &resources).await
        })
        .await?
    }

    pub async fn initiate(
        &self,
        connection: &Connection,
        mut send: SendStream,
        recv: RecvStream,
    ) -> io::Result<()> {
        let peer = connection.remote_id();
        send.write_all(&[GROUP_STREAM])
            .await
            .map_err(io::Error::other)?;
        let mut wire = DatabaseTransport::new(send, recv);
        self.reconcile(peer, &mut wire, SyncRole::Initiator).await?;
        wire.send(self.inventory(peer).await?).await?;
        self.admit(connection, &wire.receive().await?).await
    }
}

/// Runs a provisioned Node until the operator requests shutdown.
///
/// # Errors
/// Returns an error if the identity, network, group or local stores cannot be opened.
pub async fn run(root: &Path, key: SecretKey, shutdown: CancellationToken) -> io::Result<()> {
    let network: Network = serde_json::from_slice(&fs::read(root.join("network.json"))?)?;
    let local = key.public();
    let database = Database::open_existing(root.join("group.redb")).map_err(io::Error::other)?;
    let group = Group::read(&database).await.map_err(io::Error::other)?;
    let addresses = MemoryLookup::new();
    let peers = EndpointIdStore::new();
    for (&id, &addr) in &network.peers {
        addresses.add_endpoint_info(EndpointAddr::new(id).with_ip_addr(addr));
    }
    let (changes, receiver) = watch::channel(());
    let group = Arc::new(NodeGroup {
        local,
        state: Mutex::new(State {
            database,
            group,
            ready: BTreeMap::new(),
            resources: BTreeSet::new(),
        }),
        changes,
        admission: OnceLock::new(),
    });
    group.update_peers(&network, &peers).await;
    let endpoint = Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .hooks(AllowlistHook::new(
            peers.clone(),
            Arc::new(AtomicBool::new(false)),
            AlpnAllowlist::default(),
        ))
        .bind_addr(network.bind)
        .map_err(io::Error::other)?
        .address_lookup(addresses)
        .bind()
        .await
        .map_err(io::Error::other)?;
    let server = Server::new(endpoint, peers.clone());
    let replicas = root.join("replicas");
    fs::create_dir_all(&replicas)?;
    let db = Arc::new(DatabaseRuntime::new(&root.join("databases"), &replicas)?);
    let files = Arc::new(ScopedFileSystemRuntime::new(
        root.join("filesystems"),
        &replicas,
        local,
    )?);
    group.refresh(&db, &files).await?;
    let resources = Arc::new(ResourceStore::new(Some(db.clone()), Some(files.clone())));
    services::serve(root, || NodeStores::open(root, resources), shutdown.clone()).await?;
    let mut runtime = StorageReplicationRuntime::start(
        server,
        LocalReplicationAuthorizer::from_group(group.clone()),
        None,
        db.clone(),
        files.clone(),
        ExchangeTracker::default(),
        shutdown.clone(),
    );
    let _admission = runtime.set_remote_policy_changes(receiver);
    runtime.start_sync(shutdown.clone())?;
    println!("Ready {local}");
    let mut databases = db.catalog_changes();
    let mut filesystems = files.catalog_changes();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut held = BTreeSet::new();
    let mut content = JoinSet::new();
    loop {
        tokio::select! {
            () = shutdown.cancelled() => break,
            _ = databases.changed() => group.refresh(&db, &files).await?,
            _ = filesystems.changed() => group.refresh(&db, &files).await?,
            _ = tick.tick() => {
                group.update_peers(&network, &peers).await;
                for resource in group.resources().await {
                    if resource.kind == "filesystem" && held.insert(resource.clone()) {
                        content.spawn(hold_content(files.clone(), resource));
                    }
                }
                let exchanges = peers.ids().into_iter().filter(|peer| local < *peer)
                    .map(|peer| exchange(&runtime, peer));
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    _ = futures::future::join_all(exchanges) => {}
                }
            }
        }
    }
    content.shutdown().await;
    runtime.shutdown().await
}

/// Keeps the bytes of every current file on this Node. Metadata sync alone does not fetch them.
async fn hold_content(files: Arc<ScopedFileSystemRuntime<EndpointId>>, resource: ReplicaResource) {
    let (Ok(application_id), Ok(id)) = (
        resource.application_id.parse(),
        FileSystemId::parse(&resource.resource_id),
    ) else {
        return;
    };
    let owner = ResourceOwner {
        user_sub: resource.owner_subject,
        application_id,
    };
    let first = Duration::from_millis(250);
    let mut retry = first;
    loop {
        match fetch_content(&files, &owner, id).await {
            Ok(None) => return,
            Ok(Some(mut changes)) => {
                changes.changed().await;
                retry = first;
            }
            Err(error) => {
                log::debug!("File System {id:?} content pending: {error}");
                tokio::time::sleep(retry).await;
                retry = (retry * 2).min(Duration::from_secs(30));
            }
        }
    }
}

/// Fetches missing content once and returns a subscription to later changes, or `None` if the
/// Resource is deleted. The caller waits without a handle, so deletion can close the store.
async fn fetch_content(
    files: &ScopedFileSystemRuntime<EndpointId>,
    owner: &ResourceOwner,
    id: FileSystemId,
) -> Result<Option<ContentChanges>, String> {
    if files.is_tombstoned(owner, id).await? {
        return Ok(None);
    }
    let filesystem = files.open_resource(owner, id).await?;
    let changes = filesystem
        .content_changes()
        .await
        .map_err(|error| error.to_string())?;
    if filesystem
        .needs_content_materialization("")
        .await
        .map_err(|error| error.to_string())?
    {
        files
            .set_resource_residency(owner, id, Residency::Full)
            .await?;
    }
    Ok(Some(changes))
}

async fn exchange(runtime: &StorageReplicationRuntime, peer: EndpointId) {
    match tokio::time::timeout(TIMEOUT, runtime.exchange_group(peer)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => log::debug!("Group exchange with {peer} pending: {error}"),
        Err(_) => log::debug!("Group exchange with {peer} timed out"),
    }
}
