//! Syncs the accounts, the policy and the encrypted issuer keys between full Nodes.

use std::{collections::BTreeMap, io, sync::Arc, time::Duration};

use db::{DatabaseTransport, Store};
use iroh::{
    EndpointId,
    endpoint::{Connection, RecvStream, SendStream},
};
use iroh_chain::Server;
use ofdb_kv::history::{Continuation, SyncRole as KvRole};
use ofdb_sql::{SessionConfig, SyncRole, SyncTransport};
use ofdb_sync::ChangeSubscription;
use tokio::{
    task::JoinHandle,
    time::{interval, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    account_stores::{ACCOUNT_STORES, AccountStore, AccountStores, PeerSync, now},
    data_protocol::PeerConnections,
    database_protocol::{
        AuthorizedTransport, FrameAuthorizer, KV_STREAM_FRAME_BYTES, check_apply, kv_sync_error,
        sql_sync_error,
    },
    database_sessions::Resumable,
    node_group::{AccountPeer, NodeGroup},
    replica_access::{Access, SessionAccess},
    replication_admission::ReplicationAdmission,
    sync_limits::{SESSION_TIMEOUT, kv_sync_config},
};

pub const ACCOUNT_STREAM: u8 = 5;
const INTERVAL: Duration = Duration::from_secs(1);
/// The saved comparison is never older than this while the other Node is connected.
const SAVE_SECONDS: u64 = 60;

#[derive(Clone)]
pub struct AccountExchange {
    pub group: Arc<NodeGroup>,
    pub server: Server,
    pub connections: PeerConnections,
    pub admission: ReplicationAdmission,
    pub stores: Arc<AccountStores>,
    pub cancellation: CancellationToken,
}

impl AccountExchange {
    /// Keeps the accounts of this Node equal to those of the other full Nodes until shutdown.
    pub async fn run(self) {
        for store in ACCOUNT_STORES {
            self.settle(store).await;
        }
        let mut opened = self.stores.subscribe();
        let mut changes = self.stores.changes();
        let mut sessions = BTreeMap::<EndpointId, JoinHandle<()>>::new();
        let mut tick = interval(INTERVAL);
        let mut stale = true;
        loop {
            tokio::select! {
                () = self.cancellation.cancelled() => break,
                _ = opened.changed() => {
                    changes = self.stores.changes();
                    stale = true;
                    continue;
                }
                () = change(&mut changes), if !stale => {
                    stale = true;
                    continue;
                }
                _ = tick.tick() => {}
            }
            if let Err(error) = self.compare(&mut stale, &mut sessions).await {
                log::warn!("The accounts of this Node are not available: {error}");
            }
        }
        for session in sessions.into_values() {
            let _ = session.await;
        }
    }

    /// Compares the accounts with each connected Node, and starts an exchange where they differ.
    async fn compare(
        &self,
        stale: &mut bool,
        sessions: &mut BTreeMap<EndpointId, JoinHandle<()>>,
    ) -> io::Result<()> {
        let full = self.group.is_full().await;
        self.stores.open(full)?;
        if !full {
            self.group.set_accounts(None).await;
            *stale = true;
            return Ok(());
        }
        if *stale {
            // A change after this line makes the revision stale again.
            *stale = false;
            let revision = self
                .stores
                .revision()
                .await
                .inspect_err(|_| *stale = true)?;
            self.group.set_accounts(revision).await;
        }
        let (own, peers) = self.group.account_peers().await;
        sessions.retain(|_, session| !session.is_finished());
        for peer in &peers {
            if peer.accounts != own
                && self.group.endpoint_id() < peer.id
                && !sessions.contains_key(&peer.id)
            {
                let (exchange, id) = (self.clone(), peer.id);
                sessions.insert(id, tokio::spawn(async move { exchange.sync(id).await }));
            }
        }
        if own.is_some() {
            self.record(&peers, |peer| peer.accounts == own).await?;
        }
        Ok(())
    }

    /// Saves how the accounts compare with the other Nodes.
    async fn record(
        &self,
        peers: &[AccountPeer],
        same: impl Fn(&AccountPeer) -> bool,
    ) -> io::Result<()> {
        let now = now();
        let mut sync = self.stores.read_sync()?;
        let before = sync.clone();
        let members = self.group.members().await;
        sync.peers.retain(|id, _| {
            members
                .iter()
                .any(|member| member.public_key == id.to_string())
        });
        for peer in peers {
            let same = same(peer);
            let known = sync.peers.get(&peer.id);
            if known.is_some_and(|known| {
                known.same == same
                    && known.name == peer.name
                    && now.saturating_sub(known.compared) < SAVE_SECONDS
            }) {
                continue;
            }
            let last_same = if same {
                sync.freed = false;
                Some(now)
            } else {
                known.and_then(|known| known.last_same)
            };
            let name = peer.name.clone();
            sync.peers.insert(
                peer.id,
                PeerSync {
                    name,
                    compared: now,
                    same,
                    last_same,
                },
            );
        }
        if sync != before {
            self.stores.save_sync(&sync)?;
        }
        self.stores.set_arrived(self.group.is_first().await, &sync);
        Ok(())
    }

    async fn sync(&self, peer: EndpointId) {
        for index in 0..ACCOUNT_STORES.len() {
            if let Err(error) = self.initiate(peer, index).await {
                log::debug!("Account sync with {peer} pending: {error}");
                return;
            }
        }
    }

    async fn initiate(&self, peer: EndpointId, index: usize) -> io::Result<()> {
        let Some(connection) = self.connections.get(&self.server, peer) else {
            return Err(io::ErrorKind::NotConnected.into());
        };
        self.authorize(&connection).await.require("accounts")?;
        let (mut send, recv) = connection.open_bi().await.map_err(io::Error::other)?;
        let index_byte = u8::try_from(index).expect("few account stores");
        send.write_all(&[ACCOUNT_STREAM, index_byte])
            .await
            .map_err(io::Error::other)?;
        self.exchange(connection, index, send, recv, SyncRole::Initiator)
            .await
    }

    /// Answers another full Node. Every other Node gets no byte.
    pub async fn accept(
        &self,
        connection: Connection,
        send: SendStream,
        mut recv: RecvStream,
    ) -> io::Result<()> {
        self.authorize(&connection).await.require("accounts")?;
        let mut index = [0];
        timeout(SESSION_TIMEOUT, recv.read_exact(&mut index))
            .await?
            .map_err(io::Error::other)?;
        self.exchange(connection, index[0].into(), send, recv, SyncRole::Responder)
            .await
    }

    async fn exchange(
        &self,
        connection: Connection,
        index: usize,
        send: SendStream,
        recv: RecvStream,
        role: SyncRole,
    ) -> io::Result<()> {
        let store = *ACCOUNT_STORES
            .get(index)
            .ok_or(io::ErrorKind::InvalidData)?;
        let peer = connection.remote_id();
        let opened = self.stores.get(store).ok_or(io::ErrorKind::NotFound)?;
        let generation = self.admission.generation();
        let session = SessionAccess::default();
        let (exchange, record) = (self.clone(), session.clone());
        let authorize: FrameAuthorizer = Arc::new(move || {
            let (exchange, connection, record) =
                (exchange.clone(), connection.clone(), record.clone());
            Box::pin(async move {
                let access = exchange.authorize(&connection).await;
                // A policy change during the check makes its result stale.
                let current = exchange.admission.generation() == generation;
                record.record(if current { access } else { Access::Unavailable })
            })
        });
        let mut transport = DatabaseTransport::new(send, recv);
        if matches!(opened, AccountStore::Kv(_)) {
            transport = transport.with_frame_limit(KV_STREAM_FRAME_BYTES);
        }
        let work = timeout(
            SESSION_TIMEOUT,
            Box::pin(exchange_store(
                &opened,
                transport,
                role,
                authorize,
                self.cancellation.clone(),
            )),
        );
        let result = tokio::select! {
            () = self.cancellation.cancelled() => None,
            result = self.admission.run(&self.server, peer, work) => result,
        };
        // A session that stopped early can have applied some batches.
        self.settle(store).await;
        let Some(result) = result else {
            return Err(io::ErrorKind::Interrupted.into());
        };
        session.classify(result.map_err(io::Error::from).flatten())
    }

    async fn settle(&self, store: Store) {
        if let Err(error) = self.stores.settle(store).await {
            log::warn!(
                "Concurrent changes in the {} store are not settled: {error}",
                store.name()
            );
        }
    }

    async fn authorize(&self, connection: &Connection) -> Access {
        if self.cancellation.is_cancelled() || !self.admission.allows() {
            Access::Unavailable
        } else if !self.server.peers().contains(connection.remote_id()) {
            Access::Denied
        } else {
            self.group.account_access(connection).await
        }
    }
}

async fn change(changes: &mut Option<ChangeSubscription>) {
    let open = match changes {
        Some(changes) => changes.changed().await,
        None => false,
    };
    if !open {
        std::future::pending::<()>().await;
    }
}

/// Exchanges the whole history of one store. `authorize` runs before each frame and each apply.
async fn exchange_store<T>(
    store: &AccountStore,
    transport: T,
    role: SyncRole,
    authorize: FrameAuthorizer,
    cancellation: CancellationToken,
) -> io::Result<()>
where
    T: SyncTransport<Error = io::Error> + Send,
{
    let mut transport = AuthorizedTransport {
        transport,
        authorize: authorize.clone(),
    };
    let check = || check_apply(authorize.clone(), cancellation.clone());
    match store {
        AccountStore::Sql(database) => database
            .history_session()
            .exchange(&mut transport, &SessionConfig::default(), role, check)
            .await
            .map(drop)
            .map_err(sql_sync_error),
        AccountStore::Kv(database) => {
            let role = match role {
                SyncRole::Initiator => KvRole::Initiator,
                SyncRole::Responder => KvRole::Responder,
            };
            let config = ofdb_kv::SyncConfig {
                max_frame_bytes: KV_STREAM_FRAME_BYTES,
                ..kv_sync_config()
            };
            database
                .exchange_history(
                    &mut Resumable {
                        transport: &mut transport,
                        continuation: &mut Continuation::default(),
                    },
                    role,
                    config,
                    check,
                )
                .await
                .map_err(kv_sync_error)
        }
    }
}

#[cfg(test)]
#[path = "account_sync_tests.rs"]
mod tests;
