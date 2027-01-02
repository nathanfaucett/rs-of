use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

use db::{
    DatabaseTransport, Store,
    device_group::{Change, Data, Device, Group, protocol},
};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, SecretKey,
    address_lookup::MemoryLookup,
    endpoint::{Connection, RecvStream, SendStream, presets},
};
use iroh_chain::{EndpointIdStore, Server};
use ofdb_sql::{
    Database, Migration, SessionConfig, SyncRole, SyncTransport, history::HistoryRevision,
};
use serde::{Deserialize, Serialize};
use storage_service::{
    database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio::sync::{Mutex, broadcast::error::RecvError, watch};
use uuid::Uuid;

use crate::{
    account_stores::{AccountStores, Revision},
    copy_release::holds_copy,
    pairing::{Invite, Pairing, PairingError, PendingInvite},
    replica_access::{Access, LocalCopy, ReplicaResource, valid_resource},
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
    /// Whether the Node still holds data that its rule does not include.
    /// `None` until the Node reports it for its current rule.
    pub holds_data_outside_rule: Option<bool>,
    /// Whether the Node holds the same accounts, policy and issuer keys as this Node.
    /// `None` if this Node holds none, or if the other Node has a Sync Rule or did not report.
    pub has_current_accounts: Option<bool>,
}

fn includes(device: &Device, resource: &ReplicaResource) -> bool {
    device.permits(&resource.application_id, &resource.owner_subject)
}

pub fn endpoint_addr(peer: EndpointId, addresses: &[SocketAddr]) -> EndpointAddr {
    addresses
        .iter()
        .fold(EndpointAddr::new(peer), |addr, &socket| {
            addr.with_ip_addr(socket)
        })
}

/// What a Node tells another Node after they exchanged the group.
#[derive(Deserialize, Serialize)]
struct Inventory {
    resources: BTreeSet<ReplicaResource>,
    report: Option<RuleReport>,
    /// The accounts of this Node, sent only to a Node that may hold them.
    accounts: Option<Revision>,
}

/// Whether a Node still holds data that this rule does not include.
#[derive(Deserialize, Serialize)]
struct RuleReport {
    applications: Vec<String>,
    users: Vec<String>,
    holds_data_outside: bool,
}

struct State {
    database: Database,
    group: Group,
    network: Network,
    /// Connections whose group exchange finished. Only these exchange Resources.
    ready: BTreeMap<EndpointId, usize>,
    resources: BTreeSet<ReplicaResource>,
    /// Resources in the catalogs of this Node, and whether it holds data of each one.
    /// `None` until the catalogs are read.
    local: Option<BTreeMap<ReplicaResource, bool>>,
    reports: BTreeMap<EndpointId, RuleReport>,
    /// The account stores of which this Node has a file.
    account_files: Vec<Store>,
    accounts: Option<Revision>,
    peer_accounts: BTreeMap<EndpointId, Option<Revision>>,
}

/// A connected Node that holds all accounts.
pub struct AccountPeer {
    pub id: EndpointId,
    pub name: String,
    pub accounts: Option<Revision>,
}

async fn revision_of(database: &Database) -> io::Result<HistoryRevision> {
    database.history_revision().await.map_err(io::Error::other)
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
    /// Returns an error if the group cannot be read or changed.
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
                local: None,
                reports: BTreeMap::new(),
                account_files: Vec::new(),
                accounts: None,
                peer_accounts: BTreeMap::new(),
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
                holds_data_outside_rule: if device.full() {
                    Some(false)
                } else if device.key == local {
                    self.report(&state).map(|report| report.holds_data_outside)
                } else {
                    device
                        .key
                        .parse()
                        .ok()
                        .and_then(|peer: EndpointId| state.reports.get(&peer))
                        .filter(|report| {
                            report.applications == device.applications
                                && report.users == device.users
                        })
                        .map(|report| report.holds_data_outside)
                },
                has_current_accounts: self.has_current_accounts(&state, device),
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

    /// File Systems of which this Node keeps the content.
    pub async fn file_systems(&self) -> BTreeSet<ReplicaResource> {
        let state = self.state.lock().await;
        let Some(own) = state.group.trusted(&self.local.to_string()) else {
            return BTreeSet::new();
        };
        state
            .resources
            .iter()
            .filter(|resource| resource.kind == "filesystem" && includes(own, resource))
            .cloned()
            .collect()
    }

    /// Copies on this Node that its own rule does not include.
    pub async fn copies_outside_rule(&self) -> Vec<LocalCopy> {
        self.outside_copies(&*self.state.lock().await)
    }

    fn outside_copies(&self, state: &State) -> Vec<LocalCopy> {
        let resources = self.outside_rule(state).cloned().map(LocalCopy::Resource);
        let accounts = self.accounts_outside_rule(state).iter().copied();
        resources.chain(accounts.map(LocalCopy::Accounts)).collect()
    }

    fn accounts_outside_rule<'a>(&self, state: &'a State) -> &'a [Store] {
        if self.limited(state) {
            &state.account_files
        } else {
            &[]
        }
    }

    fn full(&self, state: &State) -> bool {
        state
            .group
            .trusted(&self.local.to_string())
            .is_some_and(Device::full)
    }

    fn limited(&self, state: &State) -> bool {
        let own = state.group.trusted(&self.local.to_string());
        own.is_some_and(|own| !own.full())
    }

    /// Whether this Node is a member without a Sync Rule.
    pub async fn is_full(&self) -> bool {
        self.full(&*self.state.lock().await)
    }

    /// Only a full member can keep the services of an Installation.
    ///
    /// # Errors
    /// Returns an error for a Node that has a Sync Rule or is not a member.
    pub async fn require_full(&self) -> io::Result<()> {
        if self.is_full().await {
            Ok(())
        } else {
            Err(io::Error::other("this Node is not a full group member"))
        }
    }

    /// Whether this Node is a member with a Sync Rule.
    pub async fn is_limited(&self) -> bool {
        self.limited(&*self.state.lock().await)
    }

    /// Waits until this Node has a Sync Rule.
    pub async fn narrowed(&self) {
        let mut changes = self.subscribe();
        while !self.is_limited().await {
            let _ = changes.changed().await;
        }
    }

    /// Whether this Node started the group, so that its first accounts do not come from
    /// another Node. Member IDs are in the order of their creation.
    pub async fn is_first(&self) -> bool {
        self.first(&*self.state.lock().await)
    }

    fn first(&self, state: &State) -> bool {
        let first = state.group.members().min_by_key(|(id, _)| *id);
        first.is_some_and(|(_, device)| device.key == self.local.to_string())
    }

    fn has_current_accounts(&self, state: &State, device: &Device) -> Option<bool> {
        let own = state.accounts.as_ref().filter(|_| device.full())?;
        let peer: EndpointId = device.key.parse().ok()?;
        if peer == self.local {
            return Some(true);
        }
        let known = state.peer_accounts.get(&peer)?;
        Some(known.as_ref() == Some(own))
    }

    pub async fn set_accounts(&self, accounts: Option<Revision>) {
        self.state.lock().await.accounts = accounts;
    }

    /// The accounts of this Node, and the connected Nodes that may hold them.
    pub async fn account_peers(&self) -> (Option<Revision>, Vec<AccountPeer>) {
        let state = self.state.lock().await;
        let peers = state.ready.keys().filter_map(|&id| {
            let device = state.group.trusted(&id.to_string())?;
            let accounts = *state.peer_accounts.get(&id)?;
            self.shares_accounts(&state.group, id).then(|| AccountPeer {
                id,
                name: device.name.clone(),
                accounts,
            })
        });
        (state.accounts, peers.collect())
    }

    /// Whether this connection may carry accounts, policy and issuer keys.
    pub async fn account_access(&self, connection: &Connection) -> Access {
        let peer = connection.remote_id();
        let state = self.state.lock().await;
        if !self.shares_accounts(&state.group, peer) {
            Access::Denied
        } else if state.ready.get(&peer) == Some(&connection.stable_id()) {
            Access::Granted
        } else {
            Access::Unavailable
        }
    }

    /// Only Nodes without a Sync Rule hold accounts. This holds in both directions.
    fn shares_accounts(&self, group: &Group, peer: EndpointId) -> bool {
        group.permits(&self.local.to_string(), &peer.to_string(), Data::Service)
    }

    /// A Node that is not a member has no rule, so it frees nothing.
    fn outside_rule<'a>(&self, state: &'a State) -> impl Iterator<Item = &'a ReplicaResource> {
        let own = state.group.trusted(&self.local.to_string());
        state
            .local
            .iter()
            .flatten()
            .filter(move |(resource, held)| {
                **held && own.is_some_and(|own| !includes(own, resource))
            })
            .map(|(resource, _)| resource)
    }

    fn report(&self, state: &State) -> Option<RuleReport> {
        let own = state.group.trusted(&self.local.to_string())?;
        state.local.as_ref()?;
        Some(RuleReport {
            applications: own.applications.clone(),
            users: own.users.clone(),
            holds_data_outside: self.outside_rule(state).next().is_some()
                || !self.accounts_outside_rule(state).is_empty(),
        })
    }

    /// Connected Nodes that keep every Resource.
    pub async fn full_peers(&self) -> Vec<EndpointId> {
        let state = self.state.lock().await;
        state
            .ready
            .keys()
            .copied()
            .filter(|peer| {
                state
                    .group
                    .trusted(&peer.to_string())
                    .is_some_and(Device::full)
            })
            .collect()
    }

    pub async fn revision(&self) -> io::Result<HistoryRevision> {
        revision_of(&self.state.lock().await.database).await
    }

    /// Checks that `limited` may free its copy because `full` keeps one. This is true only in
    /// the group state `revision`. The group cannot change while the returned value lives.
    pub async fn permit_release(
        &self,
        full: EndpointId,
        limited: EndpointId,
        copy: &LocalCopy,
        revision: HistoryRevision,
    ) -> Option<impl Send + use<'_>> {
        let state = self.state.lock().await;
        let keeps = state
            .group
            .trusted(&full.to_string())
            .is_some_and(Device::full);
        let excluded = state
            .group
            .trusted(&limited.to_string())
            .is_some_and(|device| match copy {
                LocalCopy::Resource(resource) => !includes(device, resource),
                LocalCopy::Accounts(_) => {
                    !state
                        .group
                        .permits(&full.to_string(), &limited.to_string(), Data::Service)
                }
            });
        let current = state.database.history_revision().await.ok()?;
        (keeps && excluded && current == revision).then_some(state)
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
        accounts: &AccountStores,
    ) -> io::Result<()> {
        let account_files = accounts.held()?;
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
        let mut local = BTreeMap::new();
        for resource in inventory {
            let held = holds_copy(db, files, &resource).await?;
            local.insert(resource, held);
        }
        let mut state = self.state.lock().await;
        // A Resource that left the catalogs was freed. It can arrive again from another Node.
        for (resource, _) in state.local.take().into_iter().flatten() {
            if !local.contains_key(&resource) {
                state.resources.remove(&resource);
            }
        }
        let known = state.resources.len();
        state.resources.extend(local.keys().cloned());
        let outside = |state: &State| {
            self.outside_rule(state).count() + self.accounts_outside_rule(state).len()
        };
        let before = outside(&state);
        state.local = Some(local);
        state.account_files = account_files;
        if state.resources.len() != known || outside(&state) > before {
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
        let revision = self.checked_revision(peer).await?;
        wire.send(revision.to_vec()).await?;
        let other = wire.receive().await?;
        if other == revision {
            return Ok(());
        }
        let restore = other.is_empty() && role == SyncRole::Responder;
        let (full, snapshot) = self.snapshot(peer).await?;
        if restore && !full {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if restore {
            self.serve_restore(peer, wire, &snapshot).await?;
            return Err(io::Error::other("the new Node restored the group"));
        }
        // A Node with a Sync Rule learns the group but sends no changes.
        let sent = if full {
            snapshot
        } else {
            Database::in_memory()
        };
        let remote = self.transfer(peer, wire, role, &sent).await?;
        self.adopt_remote(peer, &other, &remote).await
    }

    async fn checked_revision(&self, peer: EndpointId) -> io::Result<HistoryRevision> {
        let state = self.state.lock().await;
        self.check(&state.group, peer)?;
        revision_of(&state.database).await
    }

    /// Copies the group, and returns whether this Node can change it.
    async fn snapshot(&self, peer: EndpointId) -> io::Result<(bool, Database)> {
        let state = self.state.lock().await;
        self.check(&state.group, peer)?;
        let full = self.full(&state);
        let snapshot = state
            .database
            .pin_history()
            .await
            .map_err(io::Error::other)?
            .into_memory_database()
            .await
            .map_err(io::Error::other)?;
        drop(state);
        Ok((full, snapshot))
    }

    /// Exchanges both original histories, to validate immutable keys and retained removals.
    async fn transfer(
        &self,
        peer: EndpointId,
        wire: &mut DatabaseTransport,
        role: SyncRole,
        sent: &Database,
    ) -> io::Result<Database> {
        let remote = Database::in_memory();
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
        Ok(remote)
    }

    /// Adopts the group of a full Node if it knows something new.
    async fn adopt_remote(
        &self,
        peer: EndpointId,
        announced: &[u8],
        remote: &Database,
    ) -> io::Result<()> {
        let received = revision_of(remote).await?;
        let silent = received == revision_of(&Database::in_memory()).await?;
        let mut state = self.state.lock().await;
        self.check(&state.group, peer)?;
        if silent
            || !state
                .group
                .permits(&peer.to_string(), &self.local.to_string(), Data::Group)
        {
            return Ok(());
        }
        if received != announced {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let current = revision_of(&state.database).await?;
        if current == received {
            return Ok(());
        }
        let candidate = Group::stage(&state.database, remote)
            .await
            .map_err(io::Error::other)?;
        if revision_of(&candidate).await? == current {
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
            .collect();
        let inventory = Inventory {
            resources,
            report: self.report(&state),
            accounts: state
                .accounts
                .filter(|_| self.shares_accounts(&state.group, peer)),
        };
        drop(state);
        postcard::to_allocvec(&inventory).map_err(io::Error::other)
    }

    async fn admit(&self, connection: &Connection, bytes: &[u8]) -> io::Result<()> {
        let peer = connection.remote_id();
        let Inventory {
            mut resources,
            report,
            accounts,
        } = postcard::from_bytes(bytes).map_err(io::Error::other)?;
        if !resources.iter().all(valid_resource) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut state = self.state.lock().await;
        self.check(&state.group, peer)?;
        // The peer can hold an older group, or ignore the rules.
        resources.retain(|resource| self.shares(&state.group, peer, resource));
        match report {
            Some(report) => state.reports.insert(peer, report),
            None => state.reports.remove(&peer),
        };
        state.peer_accounts.insert(peer, accounts);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_confirmation_ends_when_the_rule_or_the_members_change() {
        let root = tempfile::tempdir().expect("root");
        let group = NodeGroup::create(root.path(), SecretKey::generate(), "Services")
            .await
            .expect("group");
        let services = group.endpoint_id();
        let (limited, other) = (
            SecretKey::generate().public(),
            SecretKey::generate().public(),
        );
        for (id, key) in [("limited", limited), ("other", other)] {
            let device = Device {
                key: key.to_string(),
                name: id.to_owned(),
                applications: Vec::new(),
                users: Vec::new(),
            };
            group.apply(id, Change::Add(device)).await.expect("add");
        }
        let id = || Uuid::now_v7().to_string();
        let resource = LocalCopy::Resource(ReplicaResource {
            owner_subject: id(),
            application_id: id(),
            kind: "sql".to_owned(),
            resource_id: id(),
        });
        let accounts = LocalCopy::Accounts(Store::Identity);
        let permits = async |full, revision| {
            let permitted = async |copy| {
                let permit = group.permit_release(full, limited, copy, revision);
                permit.await.is_some()
            };
            let resource = permitted(&resource).await;
            assert_eq!(permitted(&accounts).await, resource);
            resource
        };
        let revision = async || group.revision().await.expect("revision");

        assert!(!permits(services, revision().await).await, "no rule");
        let narrow = vec![id()];
        let narrowed = group.set_rule("limited", narrow.clone(), Vec::new()).await;
        narrowed.expect("narrow");
        let confirmed = revision().await;
        assert!(permits(services, confirmed).await);
        assert!(permits(other, confirmed).await);
        assert!(!permits(limited, confirmed).await, "a limited Node");

        let widened = group.set_rule("limited", Vec::new(), Vec::new()).await;
        widened.expect("widen");
        assert!(!permits(services, confirmed).await, "a wider rule");
        let narrowed = group.set_rule("limited", narrow, Vec::new()).await;
        narrowed.expect("narrow again");
        let confirmed = revision().await;
        group.remove("other").await.expect("remove");
        assert!(!permits(other, confirmed).await, "a removed Node");
        assert!(!permits(other, revision().await).await, "a removed Node");
        assert!(!permits(services, confirmed).await, "an old confirmation");
        assert!(permits(services, revision().await).await);
    }
}
