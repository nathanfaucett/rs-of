//! Frees the local copies that the Sync Rule of this Node no longer includes.
//!
//! A full Node first confirms that it holds the same history and content. The copy then goes
//! away only if neither its history nor the group changed since the claim.

use std::{collections::BTreeMap, io, sync::Arc, time::Duration};

use db::{DatabaseTransport, Store};
use file_system::{CatalogEntry, FileSystemId};
use iroh::{
    EndpointId,
    endpoint::{Connection, RecvStream, SendStream},
};
use iroh_chain::Server;
use of_model::id::Id;
use ofdb_kv::{Database as KvDatabase, history::KvHeads};
use ofdb_sql::{
    Database, SyncKey, SyncTransport,
    history::{HistoryRevision, StateDigest, SyncStateUnit, history_revision_from_digests},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use storage_service::{
    ResourceOwner, database_runtime::DatabaseRuntime, scoped_file_system::ScopedFileSystemRuntime,
};
use tokio::{
    sync::OwnedMutexGuard,
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    account_stores::{AccountStore, AccountStores},
    data_protocol::PeerConnections,
    node_group::NodeGroup,
    replica_access::{LocalCopy, ReplicaResource, valid_copy},
};

pub const RELEASE_STREAM: u8 = 4;
/// Entries of one claim message. Row history is sent only where the two Nodes differ.
const CLAIM_ENTRIES: usize = 1024;
const ROW_BATCH_BYTES: usize = 1024 * 1024;
/// One row history can be 8 MiB, and a message holds whole rows.
const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;
/// A full Node reads all content of a File System again before it confirms it.
const CONFIRM_TIMEOUT: Duration = Duration::from_secs(600);
/// The full Node keeps its content longer than the limited Node uses a confirmation.
const USE_TIMEOUT: Duration = Duration::from_secs(20);
const HOLD_TIMEOUT: Duration = Duration::from_secs(60);
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(30);

/// Says which copy a limited Node wants to free, and in which state of the group.
#[derive(Deserialize, Serialize)]
struct Claim {
    copy: LocalCopy,
    group: HistoryRevision,
    /// The limited Node holds a Tombstone, so only the Tombstone must be known.
    deleted: bool,
    /// The name of a live database or KV store. It is not part of the history.
    name: Option<String>,
}

/// What the limited Node holds. The full Node answers each message.
#[derive(Deserialize, Serialize)]
enum Evidence {
    Rows(Vec<(SyncKey, StateDigest)>),
    RowHistory(Vec<SyncStateUnit>),
    Heads(Vec<KvHeads>),
    Entry(CatalogEntry),
    End,
}

#[derive(Deserialize, Serialize)]
enum Answer {
    Contained,
    /// The full Node has another state of these rows and must see their history.
    Differs(Vec<u32>),
    Refused,
    Confirmed,
}

/// The exact history that a confirmation covers.
pub enum Held {
    Deleted,
    Sql(HistoryRevision),
    Kv(Vec<KvHeads>),
    FileSystem(CatalogEntry, Vec<KvHeads>),
}

/// The data of the full Node that a claim is checked against.
enum Kept {
    Deleted,
    Sql(Arc<Database>, BTreeMap<SyncKey, StateDigest>),
    Kv(Arc<KvDatabase>),
    FileSystem(ResourceOwner, FileSystemId),
}

#[derive(Clone)]
pub struct CopyRelease {
    pub group: Arc<NodeGroup>,
    pub server: Server,
    pub connections: PeerConnections,
    pub databases: Arc<DatabaseRuntime>,
    pub files: Arc<ScopedFileSystemRuntime<EndpointId>>,
    pub accounts: Arc<AccountStores>,
}

impl CopyRelease {
    /// Frees copies until shutdown. A copy that no full Node confirms stays.
    pub async fn run(self, shutdown: CancellationToken) {
        let mut group = self.group.subscribe();
        let mut retry = FIRST_RETRY;
        loop {
            let left = tokio::select! {
                () = shutdown.cancelled() => return,
                left = self.release_copies() => left,
            };
            tokio::select! {
                () = shutdown.cancelled() => return,
                changed = group.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    retry = FIRST_RETRY;
                }
                () = sleep(retry), if left => retry = (retry * 2).min(LAST_RETRY),
            }
        }
    }

    /// Returns whether copies are left that this Node must free.
    async fn release_copies(&self) -> bool {
        // A copy that was retired before a restart goes first.
        let mut left = !self.remove_retired_copies().await;
        for copy in self.group.copies_outside_rule().await {
            let mut released = false;
            for peer in self.group.full_peers().await {
                let attempt = Box::pin(self.release(peer, &copy));
                match timeout(CONFIRM_TIMEOUT, attempt)
                    .await
                    .map_err(io::Error::from)
                    .flatten()
                {
                    Ok(true) => {
                        released = true;
                        break;
                    }
                    Ok(false) => {}
                    Err(error) => {
                        log::debug!("Node {peer} did not confirm {copy:?}: {error}");
                    }
                }
            }
            left |= !released || !self.remove_retired_copies().await;
        }
        left
    }

    async fn remove_retired_copies(&self) -> bool {
        let databases = self.databases.remove_retired_copies().await;
        let files = self.files.remove_retired_copies().await;
        let files = files.map_err(io::Error::other);
        let accounts = self.accounts.open(self.group.is_full().await);
        let result = databases.and(files).and(accounts);
        if let Err(error) = &result {
            log::warn!("A retired local copy is still on this Node: {error}");
        }
        result.is_ok()
    }

    /// Retires one copy if `peer` confirms it. Returns whether the copy is retired or gone.
    async fn release(&self, peer: EndpointId, copy: &LocalCopy) -> io::Result<bool> {
        if !self.holds(copy).await? {
            return Ok(true);
        }
        let Some(connection) = self.connections.get(&self.server, peer) else {
            return Err(io::ErrorKind::NotConnected.into());
        };
        let group = self.group.revision().await?;
        let (mut send, recv) = connection.open_bi().await.map_err(io::Error::other)?;
        send.write_all(&[RELEASE_STREAM])
            .await
            .map_err(io::Error::other)?;
        let mut wire = Wire::new(send, recv);
        let (deleted, name) = match copy {
            LocalCopy::Resource(resource) => {
                (self.is_tombstoned(resource).await?, self.name(resource)?)
            }
            LocalCopy::Accounts(_) => (false, None),
        };
        wire.send(&Claim {
            copy: copy.clone(),
            group,
            deleted,
            name,
        })
        .await?;
        let held = match copy {
            _ if deleted => Some(Held::Deleted),
            LocalCopy::Resource(resource) => self.present(&mut wire, resource).await?,
            LocalCopy::Accounts(store) => self.present_accounts(&mut wire, *store).await?,
        };
        let Some(held) = held else {
            return Ok(false);
        };
        wire.send(&Evidence::End).await?;
        if !matches!(wire.receive().await?, Answer::Confirmed) {
            return Ok(false);
        }
        let permit = self
            .group
            .permit_release(peer, self.server.endpoint().id(), copy, group);
        let retire = async {
            match copy {
                LocalCopy::Resource(resource) => self.retire(resource, &held, permit).await,
                LocalCopy::Accounts(store) => self.accounts.free(*store, &held, permit).await,
            }
        };
        timeout(USE_TIMEOUT, Box::pin(retire)).await?
    }

    async fn holds(&self, copy: &LocalCopy) -> io::Result<bool> {
        match copy {
            LocalCopy::Resource(resource) => {
                holds_copy(&self.databases, &self.files, resource).await
            }
            LocalCopy::Accounts(store) => Ok(self.accounts.held()?.contains(store)),
        }
    }

    /// Retires a copy if its history did not change.
    async fn retire<P: Send>(
        &self,
        resource: &ReplicaResource,
        held: &Held,
        permit: impl Future<Output = Option<P>> + Send,
    ) -> io::Result<bool> {
        let (owner, id) = identity(resource)?;
        match held {
            Held::Deleted if resource.kind == "sql" => {
                self.databases.retire_copy(&owner, id, None, permit).await
            }
            Held::Deleted if resource.kind == "kv" => {
                self.databases
                    .retire_kv_copy(&owner, id, None, permit)
                    .await
            }
            Held::Deleted => self
                .files
                .retire_copy(&owner, file_system(id)?, None, permit)
                .await
                .map_err(io::Error::other),
            Held::Sql(revision) => {
                self.databases
                    .retire_copy(&owner, id, Some(*revision), permit)
                    .await
            }
            Held::Kv(heads) => {
                self.databases
                    .retire_kv_copy(&owner, id, Some(heads), permit)
                    .await
            }
            Held::FileSystem(entry, heads) => self
                .files
                .retire_copy(&owner, file_system(id)?, Some((entry, heads)), permit)
                .await
                .map_err(io::Error::other),
        }
    }

    /// Shows what this Node holds. Returns `None` if the full Node does not hold all of it.
    async fn present(
        &self,
        wire: &mut Wire,
        resource: &ReplicaResource,
    ) -> io::Result<Option<Held>> {
        let (owner, id) = identity(resource)?;
        let unavailable = || io::Error::other("the local copy is not available");
        match resource.kind.as_str() {
            "sql" => {
                let database = self
                    .databases
                    .open_selected(&owner, id)?
                    .ok_or_else(unavailable)?;
                present_sql(wire, &database).await
            }
            "kv" => {
                let database = self
                    .databases
                    .open_kv_selected(&owner, id)?
                    .ok_or_else(unavailable)?;
                present_kv(wire, &database).await
            }
            _ => {
                let id = file_system(id)?;
                let files = self
                    .files
                    .open_resource(&owner, id)
                    .await
                    .map_err(io::Error::other)?;
                let heads = files.history_heads().await.map_err(io::Error::other)?;
                if !present_heads(wire, &heads).await? {
                    return Ok(None);
                }
                let entry = self
                    .files
                    .catalog_entry(&owner, id)
                    .await
                    .map_err(io::Error::other)?
                    .ok_or_else(unavailable)?;
                let contained = wire.ask(&Evidence::Entry(entry.clone())).await?;
                Ok(
                    matches!(contained, Answer::Contained)
                        .then_some(Held::FileSystem(entry, heads)),
                )
            }
        }
    }

    async fn present_accounts(&self, wire: &mut Wire, store: Store) -> io::Result<Option<Held>> {
        match self.accounts.get(store) {
            Some(AccountStore::Sql(database)) => present_sql(wire, &database).await,
            Some(AccountStore::Kv(database)) => present_kv(wire, &database).await,
            None => Err(io::Error::other("the local copy is not available")),
        }
    }

    /// Answers the claim of a limited Node.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "the content must stay while the other Node uses the confirmation"
    )]
    pub async fn confirm(
        &self,
        connection: &Connection,
        send: SendStream,
        recv: RecvStream,
    ) -> io::Result<()> {
        let peer = connection.remote_id();
        let mut wire = Wire::new(send, recv);
        let claim: Claim = wire.receive().await?;
        let checked = timeout(
            CONFIRM_TIMEOUT,
            Box::pin(self.check(&mut wire, peer, &claim)),
        )
        .await
        .map_err(io::Error::from)
        .flatten();
        let held = match checked {
            Ok(held) => held,
            Err(error) => {
                wire.send(&Answer::Refused).await?;
                return Err(error);
            }
        };
        wire.send(&Answer::Confirmed).await?;
        // The other Node closes the stream when it used the confirmation.
        let _ = timeout(HOLD_TIMEOUT, wire.receive::<Evidence>()).await;
        drop(held);
        Ok(())
    }

    /// Checks that this full Node holds everything that the claim shows.
    async fn check(
        &self,
        wire: &mut Wire,
        peer: EndpointId,
        claim: &Claim,
    ) -> io::Result<Option<OwnedMutexGuard<()>>> {
        let Claim {
            copy,
            group,
            deleted,
            name,
        } = claim;
        if !valid_copy(copy) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let local = self.server.endpoint().id();
        let permitted = async || {
            self.group
                .permit_release(local, peer, copy, *group)
                .await
                .map(drop)
                .ok_or(io::ErrorKind::PermissionDenied)
        };
        permitted().await?;
        let kept = self.keep(copy, *deleted, name.as_deref()).await?;
        let mut held = None;
        loop {
            let evidence = wire.receive().await?;
            if matches!(evidence, Evidence::End) {
                break;
            }
            let answer = self.contains(&kept, evidence, &mut held).await?;
            wire.send(&answer).await?;
        }
        require(
            !matches!(kept, Kept::FileSystem(..)) || held.is_some(),
            "the content",
        )?;
        permitted().await?;
        Ok(held)
    }

    /// Opens what this full Node holds of a claimed copy.
    async fn keep(&self, copy: &LocalCopy, deleted: bool, name: Option<&str>) -> io::Result<Kept> {
        let resource = match copy {
            LocalCopy::Resource(resource) => resource,
            LocalCopy::Accounts(store) => {
                require(!deleted && name.is_none(), "such accounts")?;
                return match self.accounts.get(*store) {
                    Some(AccountStore::Sql(database)) => keep_sql(Arc::new(database)).await,
                    Some(AccountStore::Kv(database)) => Ok(Kept::Kv(database)),
                    None => Err(io::ErrorKind::NotFound.into()),
                };
            }
        };
        require(
            name.is_none() || name == self.name(resource)?.as_deref(),
            "the name",
        )?;
        if deleted {
            require(self.is_tombstoned(resource).await?, "the deletion")?;
            return Ok(Kept::Deleted);
        }
        let (owner, id) = identity(resource)?;
        match resource.kind.as_str() {
            "sql" => {
                let database = self.databases.open_retained(&owner, id)?;
                keep_sql(database.ok_or(io::ErrorKind::NotFound)?).await
            }
            "kv" => {
                let database = self.databases.open_kv_retained(&owner, id)?;
                Ok(Kept::Kv(database.ok_or(io::ErrorKind::NotFound)?))
            }
            _ => Ok(Kept::FileSystem(owner, file_system(id)?)),
        }
    }

    /// Checks one message of evidence. `held` keeps the content of a File System in place.
    async fn contains(
        &self,
        kept: &Kept,
        evidence: Evidence,
        held: &mut Option<OwnedMutexGuard<()>>,
    ) -> io::Result<Answer> {
        match (evidence, kept) {
            (Evidence::Rows(rows), Kept::Sql(_, known)) => {
                return Ok(Answer::Differs(
                    (0_u32..)
                        .zip(&rows)
                        .filter(|(_, (key, digest))| known.get(key) != Some(digest))
                        .map(|(index, _)| index)
                        .collect(),
                ));
            }
            (Evidence::RowHistory(units), Kept::Sql(database, _)) => {
                let contained = database.contains_history(units).await;
                require(contained.map_err(io::Error::other)?, "the rows")?;
            }
            (Evidence::Heads(heads), Kept::Kv(database)) => {
                let contained = database.contains_history(&heads).await;
                require(contained.map_err(io::Error::other)?, "the entries")?;
            }
            (Evidence::Heads(heads), Kept::FileSystem(owner, id)) => {
                let contained = self.files.contains_history(owner, *id, &heads).await;
                require(contained.map_err(io::Error::other)?, "the files")?;
            }
            // This comes after the heads, so it covers the content of all of them.
            (Evidence::Entry(entry), Kept::FileSystem(owner, id)) if entry.resource.id == *id => {
                *held = self
                    .files
                    .hold_content(owner, &entry)
                    .await
                    .map_err(io::Error::other)?;
                require(held.is_some(), "the content")?;
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
        Ok(Answer::Contained)
    }

    fn name(&self, resource: &ReplicaResource) -> io::Result<Option<String>> {
        let (owner, id) = identity(resource)?;
        let live = match resource.kind.as_str() {
            "sql" => self.databases.get(&owner, id)?,
            "kv" => self.databases.get_kv(&owner, id)?,
            _ => None,
        };
        Ok(live.and_then(|resource| resource.name))
    }

    async fn is_tombstoned(&self, resource: &ReplicaResource) -> io::Result<bool> {
        let (owner, id) = identity(resource)?;
        match resource.kind.as_str() {
            "sql" => self.databases.is_tombstoned(&owner, id),
            "kv" => self.databases.is_kv_tombstoned(&owner, id),
            _ => self
                .files
                .is_tombstoned(&owner, file_system(id)?)
                .await
                .map_err(io::Error::other),
        }
    }
}

async fn present_sql(wire: &mut Wire, database: &Database) -> io::Result<Option<Held>> {
    let manifest = database
        .history_manifest()
        .await
        .map_err(io::Error::other)?;
    for batch in manifest.entries.chunks(CLAIM_ENTRIES) {
        if !present_rows(wire, database, batch).await? {
            return Ok(None);
        }
    }
    Ok(Some(Held::Sql(history_revision_from_digests(
        manifest.entries.iter().map(|(key, digest)| (key, *digest)),
    ))))
}

async fn present_kv(wire: &mut Wire, database: &KvDatabase) -> io::Result<Option<Held>> {
    let heads = database.history_heads().await.map_err(io::Error::other)?;
    let contained = present_heads(wire, &heads).await?;
    Ok(contained.then_some(Held::Kv(heads)))
}

async fn keep_sql(database: Arc<Database>) -> io::Result<Kept> {
    let rows = database
        .history_manifest()
        .await
        .map_err(io::Error::other)?;
    Ok(Kept::Sql(database, rows.entries.into_iter().collect()))
}

async fn present_rows(
    wire: &mut Wire,
    database: &Database,
    rows: &[(SyncKey, StateDigest)],
) -> io::Result<bool> {
    let Answer::Differs(differs) = wire.ask(&Evidence::Rows(rows.to_vec())).await? else {
        return Ok(false);
    };
    let mut batch = Vec::new();
    let mut bytes = 0;
    for index in differs {
        let (key, _) = rows.get(index as usize).ok_or(io::ErrorKind::InvalidData)?;
        let units = database.export_history_rows(vec![key.clone()]).await;
        for unit in units.map_err(io::Error::other)? {
            bytes += unit.state.len() + unit.metadata.len();
            batch.push(unit);
        }
        if bytes >= ROW_BATCH_BYTES {
            bytes = 0;
            let history = Evidence::RowHistory(std::mem::take(&mut batch));
            if !matches!(wire.ask(&history).await?, Answer::Contained) {
                return Ok(false);
            }
        }
    }
    Ok(batch.is_empty()
        || matches!(
            wire.ask(&Evidence::RowHistory(batch)).await?,
            Answer::Contained
        ))
}

async fn present_heads(wire: &mut Wire, heads: &[KvHeads]) -> io::Result<bool> {
    for batch in heads.chunks(CLAIM_ENTRIES) {
        if !matches!(
            wire.ask(&Evidence::Heads(batch.to_vec())).await?,
            Answer::Contained
        ) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn require(holds: bool, what: &str) -> io::Result<()> {
    if holds {
        Ok(())
    } else {
        Err(io::Error::other(format!("this Node does not hold {what}")))
    }
}

fn identity(resource: &ReplicaResource) -> io::Result<(ResourceOwner, Id)> {
    let parse = |id: &str| id.parse::<Id>().map_err(io::Error::other);
    Ok((
        ResourceOwner {
            user_sub: resource.owner_subject.clone(),
            application_id: parse(&resource.application_id)?,
        },
        parse(&resource.resource_id)?,
    ))
}

fn file_system(id: Id) -> io::Result<FileSystemId> {
    FileSystemId::parse(&id.to_string()).map_err(io::Error::other)
}

/// Whether this Node keeps data of a Resource. A Tombstone alone is not data.
pub async fn holds_copy(
    databases: &DatabaseRuntime,
    files: &ScopedFileSystemRuntime<EndpointId>,
    resource: &ReplicaResource,
) -> io::Result<bool> {
    let (owner, id) = identity(resource)?;
    match resource.kind.as_str() {
        "sql" => databases.holds_copy(&owner, id),
        "kv" => databases.holds_kv_copy(&owner, id),
        _ => files
            .holds_copy(&owner, file_system(id)?)
            .await
            .map_err(io::Error::other),
    }
}

struct Wire(DatabaseTransport);

impl Wire {
    const fn new(send: SendStream, recv: RecvStream) -> Self {
        Self(DatabaseTransport::new(send, recv).with_frame_limit(MAX_MESSAGE_BYTES))
    }

    async fn send<T: Serialize + Sync>(&mut self, message: &T) -> io::Result<()> {
        let bytes = postcard::to_allocvec(message).map_err(io::Error::other)?;
        self.0.send(bytes).await
    }

    async fn receive<T: DeserializeOwned>(&mut self) -> io::Result<T> {
        postcard::from_bytes(&self.0.receive().await?).map_err(io::Error::other)
    }

    async fn ask(&mut self, evidence: &Evidence) -> io::Result<Answer> {
        self.send(evidence).await?;
        self.receive().await
    }
}
