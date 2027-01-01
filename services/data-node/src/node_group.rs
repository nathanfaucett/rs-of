use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

use db::{
    DatabaseTransport,
    device_group::{Change, Data, Device, Group, protocol},
};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, SecretKey,
    address_lookup::MemoryLookup,
    endpoint::{Connection, RecvStream, SendStream, presets},
};
use iroh_chain::{EndpointIdStore, Server};
use ofdb_sql::{Database, Migration, SessionConfig, SyncRole, SyncTransport};
use serde::{Deserialize, Serialize};
use storage_service::{
    database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio::sync::{Mutex, broadcast::error::RecvError, watch};
use uuid::Uuid;

use crate::{
    pairing::{Invite, Pairing, PairingError, PendingInvite},
    replica_access::{Access, ReplicaResource, valid_resource},
    replication_admission::ReplicationAdmission,
};

pub const GROUP_FILE: &str = "group.redb";
pub const NETWORK_FILE: &str = "network.json";
pub const GROUP_STREAM: u8 = 3;
pub const TIMEOUT: Duration = Duration::from_secs(15);

/// Local network settings. An address grants no access.
#[derive(Clone, Deserialize, Serialize)]
struct Network {
    bind: SocketAddr,
    #[serde(default)]
    peers: BTreeMap<EndpointId, Vec<SocketAddr>>,
}

impl Network {
    fn save(&self, file: &Path) -> io::Result<()> {
        let temporary = file.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        fs::rename(temporary, file)
    }
}

/// A bound endpoint that keeps its port across restarts, so that its peers can find it again.
pub struct NodeEndpoint {
    pub server: Server,
    addresses: MemoryLookup,
    file: PathBuf,
    network: Network,
}

impl NodeEndpoint {
    /// # Errors
    /// Returns an error if the settings are invalid or the address is in use.
    pub async fn bind(root: &Path, key: SecretKey) -> io::Result<Self> {
        let file = root.join(NETWORK_FILE);
        let mut network = if file.try_exists()? {
            serde_json::from_slice(&fs::read(&file)?)?
        } else {
            Network {
                bind: SocketAddr::from(([0, 0, 0, 0], 0)),
                peers: BTreeMap::new(),
            }
        };
        let addresses = MemoryLookup::new();
        for (&peer, known) in &network.peers {
            addresses.set_endpoint_info(endpoint_addr(peer, known));
        }
        let builder = Endpoint::builder(presets::Minimal)
            .secret_key(key)
            .bind_addr(network.bind)
            .map_err(io::Error::other)?
            .address_lookup(addresses.clone());
        let server = Server::bind_endpoint(builder, EndpointIdStore::new())
            .await
            .map_err(io::Error::other)?;
        if network.bind.port() == 0 {
            let port = server
                .endpoint()
                .bound_sockets()
                .into_iter()
                .find(|socket| socket.is_ipv4() == network.bind.is_ipv4())
                .ok_or_else(|| io::Error::other("the Node endpoint has no address"))?
                .port();
            network.bind.set_port(port);
            network.save(&file)?;
        }
        Ok(Self {
            server,
            addresses,
            file,
            network,
        })
    }

    /// Trusts the Node that made an invitation, so that this Node can restore the group from it.
    ///
    /// # Errors
    /// Returns an error if the address cannot be saved.
    pub fn trust(&mut self, peer: EndpointId, addresses: Vec<SocketAddr>) -> io::Result<()> {
        self.addresses
            .set_endpoint_info(endpoint_addr(peer, &addresses));
        self.server.peers().replace([peer]);
        self.network.peers.insert(peer, addresses);
        self.network.save(&self.file)
    }
}

/// A trusted device of the Node group.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Member {
    pub id: String,
    pub public_key: String,
    pub name: String,
    /// Chosen Application IDs. Empty means every Application.
    pub applications: Vec<String>,
    /// Chosen User IDs. Empty means every User.
    pub users: Vec<String>,
    /// Whether this is the Node that holds this copy of the group.
    pub local: bool,
}

pub fn endpoint_addr(peer: EndpointId, addresses: &[SocketAddr]) -> EndpointAddr {
    addresses
        .iter()
        .fold(EndpointAddr::new(peer), |addr, &socket| {
            addr.with_ip_addr(socket)
        })
}

struct State {
    database: Database,
    group: Group,
    network: Network,
    /// Connections whose group exchange finished. Only these exchange Resources.
    ready: BTreeMap<EndpointId, usize>,
    resources: BTreeSet<ReplicaResource>,
}

/// The Node group as this Node holds it, and the endpoint that syncs it.
pub struct NodeGroup {
    local: EndpointId,
    server: Server,
    addresses: MemoryLookup,
    network_file: PathBuf,
    state: Mutex<State>,
    changes: watch::Sender<()>,
    admission: OnceLock<ReplicationAdmission>,
    pairing: Pairing,
}

impl NodeGroup {
    /// Opens the group in `root`, or starts one with this Node as its first member.
    ///
    /// # Errors
    /// Returns an error if the retained group does not include this Node as a full member.
    pub async fn create(root: &Path, key: SecretKey, name: &str) -> io::Result<Arc<Self>> {
        fs::create_dir_all(root)?;
        let local = key.public().to_string();
        let database = Database::open(root.join(GROUP_FILE)).map_err(io::Error::other)?;
        let migrations =
            Migration::from_files(protocol().migrations).expect("group migrations are valid");
        database
            .client()
            .migrate(&migrations)
            .await
            .map_err(io::Error::other)?;
        let group = Group::read(&database).await.map_err(io::Error::other)?;
        if group.members().next().is_none() {
            let device = Device {
                key: local.clone(),
                name: name.to_owned(),
                applications: Vec::new(),
                users: Vec::new(),
            };
            let id = Uuid::now_v7().to_string();
            Group::change(&database, &local, &id, Change::Add(device))
                .await
                .map_err(io::Error::other)?;
        } else if !group.trusted(&local).is_some_and(Device::full) {
            return Err(io::Error::other("this Node is not a full group member"));
        }
        Self::with_database(root, key, database).await
    }

    /// Opens a group that this Node created or joined before.
    ///
    /// # Errors
    /// Returns an error if the group or network settings cannot be opened.
    pub async fn open(root: &Path, key: SecretKey) -> io::Result<Arc<Self>> {
        let database = Database::open_existing(root.join(GROUP_FILE)).map_err(io::Error::other)?;
        Self::with_database(root, key, database).await
    }

    async fn with_database(
        root: &Path,
        key: SecretKey,
        database: Database,
    ) -> io::Result<Arc<Self>> {
        let group = Group::read(&database).await.map_err(io::Error::other)?;
        let endpoint = NodeEndpoint::bind(root, key).await?;
        let node = Arc::new(Self {
            local: endpoint.server.endpoint().id(),
            server: endpoint.server,
            addresses: endpoint.addresses,
            network_file: endpoint.file,
            state: Mutex::new(State {
                database,
                group,
                network: endpoint.network,
                ready: BTreeMap::new(),
                resources: BTreeSet::new(),
            }),
            changes: watch::channel(()).0,
            admission: OnceLock::new(),
            pairing: Pairing::default(),
        });
        node.publish_peers(&*node.state.lock().await);
        node.receive_offers();
        Ok(node)
    }

    fn receive_offers(self: &Arc<Self>) {
        let mut offers = self.server.subscribe_pairing_offers();
        let node = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                let offer = match offers.recv().await {
                    Ok(offer) => offer,
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => return,
                };
                let Some(node) = node.upgrade() else { return };
                node.pairing.receive(&node.server, offer);
            }
        });
    }

    #[must_use]
    pub const fn endpoint_id(&self) -> EndpointId {
        self.local
    }

    #[must_use]
    pub const fn server(&self) -> &Server {
        &self.server
    }

    pub fn subscribe(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }

    /// Trusted members, with this Node first.
    pub async fn members(&self) -> Vec<Member> {
        let state = self.state.lock().await;
        let local = self.local.to_string();
        let mut members = state
            .group
            .members()
            .map(|(id, device)| Member {
                id: id.to_owned(),
                public_key: device.key.clone(),
                name: device.name.clone(),
                applications: device.applications.clone(),
                users: device.users.clone(),
                local: device.key == local,
            })
            .collect::<Vec<_>>();
        drop(state);
        members.sort_by_key(|member| !member.local);
        members
    }

    /// Creates a one-time invitation for one new Node.
    ///
    /// # Errors
    /// Returns an error if this Node has no address or holds too many open invitations.
    pub fn invite(&self) -> Result<Invite, PairingError> {
        self.pairing.invite(&self.server)
    }

    #[must_use]
    pub fn invitations(&self) -> Vec<PendingInvite> {
        self.pairing.pending(&self.server)
    }

    /// Adds the Node that used an invitation, then gives it the group.
    ///
    /// `public_key` is the key that the person compared, so a different Node cannot be approved.
    ///
    /// # Errors
    /// Returns an error if no such Node waits, or if it did not save the group.
    pub async fn confirm(
        self: &Arc<Self>,
        id: &str,
        public_key: &str,
        applications: Vec<String>,
        users: Vec<String>,
    ) -> Result<(), PairingError> {
        let request = self.pairing.take(&self.server, id, public_key)?;
        let node = Arc::clone(self);
        let id = id.to_owned();
        // A caller that disconnects must not leave a member that never received the group.
        tokio::spawn(async move {
            let peer = request.offer.remote_id;
            let device = Device {
                key: peer.to_string(),
                name: request.name.clone(),
                applications,
                users,
            };
            node.learn_address(peer, request.addresses.clone()).await?;
            node.apply(&id, Change::Add(device)).await?;
            if node.pairing.finish(&request).await {
                return Ok(());
            }
            node.apply(&id, Change::Remove).await?;
            Err(PairingError::Incomplete)
        })
        .await
        .map_err(|error| PairingError::Storage(error.to_string()))?
    }

    /// # Errors
    /// Returns an error if the member does not exist or the change cannot be saved.
    pub async fn rename(&self, id: &str, name: String) -> Result<(), PairingError> {
        self.apply(id, Change::Rename(name)).await
    }

    /// # Errors
    /// Returns an error for a missing member or a limit on the Node that the services use.
    pub async fn set_rule(
        &self,
        id: &str,
        applications: Vec<String>,
        users: Vec<String>,
    ) -> Result<(), PairingError> {
        let limits = !(applications.is_empty() && users.is_empty());
        if limits && self.is_local(id).await {
            return Err(PairingError::ServicesNode);
        }
        self.apply(
            id,
            Change::SetRule {
                applications,
                users,
            },
        )
        .await
    }

    /// Stops exchanges with a member, or withdraws an open invitation.
    ///
    /// # Errors
    /// Returns an error for a missing member or the Node that the services use.
    pub async fn remove(&self, id: &str) -> Result<(), PairingError> {
        if self.pairing.reject(&self.server, id).await {
            return Ok(());
        }
        if self.is_local(id).await {
            return Err(PairingError::ServicesNode);
        }
        self.apply(id, Change::Remove).await
    }

    async fn is_local(&self, id: &str) -> bool {
        self.members()
            .await
            .iter()
            .any(|member| member.local && member.id == id)
    }

    async fn apply(&self, id: &str, change: Change) -> Result<(), PairingError> {
        let mut state = self.state.lock().await;
        let known = state.group.members().any(|(member, _)| member == id);
        if known == matches!(change, Change::Add(_)) {
            return Err(PairingError::NotFound);
        }
        if let Change::Add(device) = &change
            && state.group.trusted(&device.key).is_some()
        {
            return Err(PairingError::AlreadyMember);
        }
        // Stop live exchanges first, so that none of them outlives the old group.
        self.fence();
        let changed = Group::change(&state.database, &self.local.to_string(), id, change).await;
        let group = Group::read(&state.database).await;
        if let Ok(group) = group {
            self.adopt(&mut state, group);
        }
        drop(state);
        self.changes.send_replace(());
        changed.map_err(PairingError::Storage)
    }

    async fn learn_address(
        &self,
        peer: EndpointId,
        addresses: Vec<SocketAddr>,
    ) -> Result<(), PairingError> {
        let mut state = self.state.lock().await;
        let mut network = state.network.clone();
        network.peers.insert(peer, addresses.clone());
        network
            .save(&self.network_file)
            .map_err(|error| PairingError::Storage(error.to_string()))?;
        state.network = network;
        drop(state);
        self.addresses
            .set_endpoint_info(endpoint_addr(peer, &addresses));
        Ok(())
    }

    /// Members that this Node dials. The other end of each pair waits for the connection.
    pub async fn dial_targets(&self) -> Vec<EndpointId> {
        let state = self.state.lock().await;
        state
            .network
            .peers
            .keys()
            .copied()
            .filter(|peer| self.local < *peer && self.linked(&state.group, *peer))
            .collect()
    }

    pub fn set_admission(&self, admission: ReplicationAdmission) {
        assert!(self.admission.set(admission).is_ok());
    }

    pub async fn ready(&self, connection: &Connection) -> bool {
        self.state.lock().await.ready.get(&connection.remote_id()) == Some(&connection.stable_id())
    }

    pub async fn resources(&self) -> Vec<ReplicaResource> {
        self.state.lock().await.resources.iter().cloned().collect()
    }

    pub async fn access(&self, peer: EndpointId, resource: &ReplicaResource) -> Access {
        let state = self.state.lock().await;
        if peer != self.local
            && valid_resource(resource)
            && state.ready.contains_key(&peer)
            && state.resources.contains(resource)
            && self.shares(&state.group, peer, resource)
        {
            Access::Granted
        } else {
            Access::Denied
        }
    }

    /// Whether the Sync Rules of both Nodes include a Resource. This holds in both directions.
    fn shares(&self, group: &Group, peer: EndpointId, resource: &ReplicaResource) -> bool {
        group.permits(
            &self.local.to_string(),
            &peer.to_string(),
            Data::Resource {
                application: &resource.application_id,
                owner: &resource.owner_subject,
            },
        )
    }

    fn linked(&self, group: &Group, peer: EndpointId) -> bool {
        let (local, peer) = (self.local.to_string(), peer.to_string());
        group.permits(&local, &peer, Data::Group) || group.permits(&peer, &local, Data::Group)
    }

    fn check(&self, group: &Group, peer: EndpointId) -> io::Result<()> {
        if self.linked(group, peer) {
            Ok(())
        } else {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    }

    pub async fn refresh(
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
        let restore = other.is_empty() && role == SyncRole::Responder;
        let state = self.state.lock().await;
        self.check(&state.group, peer)?;
        let full = state
            .group
            .trusted(&self.local.to_string())
            .is_some_and(Device::full);
        if restore && !full {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let snapshot = state
            .database
            .pin_history()
            .await
            .map_err(io::Error::other)?
            .into_memory_database()
            .await
            .map_err(io::Error::other)?;
        drop(state);
        if restore {
            self.serve_restore(peer, wire, &snapshot).await?;
            return Err(io::Error::other("the new Node restored the group"));
        }
        let remote = Database::in_memory();
        let nothing = Database::in_memory();
        // A Node with a Sync Rule learns the group but sends no changes.
        let sent = if full { &snapshot } else { &nothing };
        // Keep both original histories available to validate immutable keys and retained removals.
        let passes = match role {
            SyncRole::Initiator => [sent, &remote],
            SyncRole::Responder => [&remote, sent],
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
        let received = remote.history_revision().await.map_err(io::Error::other)?;
        let silent = received == nothing.history_revision().await.map_err(io::Error::other)?;
        let mut state = self.state.lock().await;
        self.check(&state.group, peer)?;
        if silent
            || !state
                .group
                .permits(&peer.to_string(), &self.local.to_string(), Data::Group)
        {
            return Ok(());
        }
        if received != other.as_slice() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let current = state
            .database
            .history_revision()
            .await
            .map_err(io::Error::other)?;
        if current == received {
            return Ok(());
        }
        let candidate = Group::stage(&state.database, &remote)
            .await
            .map_err(io::Error::other)?;
        if candidate
            .history_revision()
            .await
            .map_err(io::Error::other)?
            == current
        {
            // The peer knows nothing new, so live exchanges can go on.
            return Ok(());
        }
        let next = Group::read(&candidate).await.map_err(io::Error::other)?;
        let units = candidate.export_history().await.map_err(io::Error::other)?;
        self.fence();
        let result = state.database.import_history(units).await;
        if result.is_ok() {
            self.adopt(&mut state, next);
        }
        self.changes.send_replace(());
        result.map_err(io::Error::other)?;
        self.check(&state.group, peer)
    }

    /// Stops exchanges. Every caller must then publish a change, which starts the permitted ones.
    fn fence(&self) {
        if let Some(admission) = self.admission.get() {
            admission.fence();
        }
    }

    fn adopt(&self, state: &mut State, group: Group) {
        state.ready.retain(|id, _| self.linked(&group, *id));
        state.group = group;
        self.publish_peers(state);
    }

    fn publish_peers(&self, state: &State) {
        self.server.peers().replace(
            state
                .group
                .members()
                .filter_map(|(_, device)| device.key.parse().ok())
                .filter(|id| self.linked(&state.group, *id)),
        );
    }

    /// Sends the whole group to a member that has none yet, and waits until it is saved there.
    async fn serve_restore(
        &self,
        peer: EndpointId,
        wire: &mut DatabaseTransport,
        snapshot: &Database,
    ) -> io::Result<()> {
        snapshot
            .history_session()
            .exchange(
                wire,
                &SessionConfig::default(),
                SyncRole::Responder,
                || async {
                    let state = self.state.lock().await;
                    self.check(&state.group, peer)
                        .map_err(|error| error.to_string())
                },
            )
            .await
            .map_err(io::Error::other)?;
        wire.receive().await?;
        self.pairing.joined(peer);
        Ok(())
    }

    async fn inventory(&self, peer: EndpointId) -> io::Result<Vec<u8>> {
        let state = self.state.lock().await;
        self.check(&state.group, peer)?;
        let resources = state
            .resources
            .iter()
            .filter(|resource| self.shares(&state.group, peer, resource))
            .cloned()
            .collect::<BTreeSet<_>>();
        drop(state);
        postcard::to_allocvec(&resources).map_err(io::Error::other)
    }

    async fn admit(&self, connection: &Connection, bytes: &[u8]) -> io::Result<()> {
        let peer = connection.remote_id();
        let mut resources: BTreeSet<ReplicaResource> =
            postcard::from_bytes(bytes).map_err(io::Error::other)?;
        if !resources.iter().all(valid_resource) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut state = self.state.lock().await;
        self.check(&state.group, peer)?;
        // The peer can hold an older group, or ignore the rules.
        resources.retain(|resource| self.shares(&state.group, peer, resource));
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
