#![allow(
    clippy::future_not_send,
    reason = "browser adapters are local to one worker"
)]

use core::{convert::Infallible, fmt::Display, future::ready, mem::replace};
use std::collections::BTreeMap;

use engine::EngineError;
use history::{
    HistoryRevision, RangeCursor, RemoteDelta, SessionConfig, SyncError, SyncKey, SyncRole,
    SyncSelection, SyncStateUnit, SyncTransport,
};
use platform::{MaybeSend, MaybeSync};

use super::replica_checkpoint::{Checkpoint, checkpoint_key};
use super::staged_history::{DeltaRevisions, MAX_REPLICA_BYTES, Manifest, revision_of};
use super::{Database, DatabaseBackend, HistoryRecord, HistorySession, StagedHistory};
use crate::{Error, Uuid, error::from_engine};

/// Transport operations for an authorized browser SQL replica.
#[allow(async_fn_in_trait, reason = "browser adapters are local to one worker")]
pub trait HistoryReplicaPeer: MaybeSync {
    type Error;
    type Channel: HistoryReplicaChannel<PeerError = Self::Error>;

    fn active(&self) -> bool;
    async fn locate(&self, create: bool) -> Result<Option<String>, Self::Error>;
    async fn open(&self, id: &str, intent: ReplicaIntent) -> Result<Self::Channel, Self::Error>;
    /// Reads a durable receipt or cancels the exact uncommitted operation.
    async fn resolve(
        &self,
        id: &str,
        operation: &str,
        expected: HistoryRevision,
        candidate: HistoryRevision,
    ) -> Result<(), Self::Error>;
    /// Upgrades a private copy of the peer's history before reconciliation, if its schema
    /// differs from the local one. Run the application's migrations on it.
    async fn migrate(&self, _remote: Database) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// An admitted connection with a separate acknowledgment from the peer.
#[allow(async_fn_in_trait, reason = "browser adapters are local to one worker")]
pub trait HistoryReplicaChannel: SyncTransport<Error: Display + MaybeSend> + MaybeSend {
    type PeerError;

    /// Supplies a detached failure check for staged applies during the exchange.
    fn failure_probe(&self) -> impl Fn() -> Option<Self::PeerError> + MaybeSend + use<Self>;
    fn exchange_error(&mut self, error: SyncError<Self::Error>) -> Self::PeerError;
    /// Waits for the intent's acknowledgment. Pull returns its snapshot revision.
    /// For compare the adapter verifies the exact publication tuple.
    async fn receipt(&self) -> Result<ReplicaReceipt, Self::PeerError>;
}

async fn open<P: HistoryReplicaPeer>(
    peer: &P,
    id: &str,
    intent: ReplicaIntent,
) -> Result<P::Channel, ReplicaError<P::Error>> {
    check(peer)?;
    peer.open(id, intent).await.map_err(ReplicaError::Peer)
}

async fn acknowledge<P: HistoryReplicaPeer>(
    peer: &P,
    transport: &P::Channel,
) -> Result<ReplicaReceipt, ReplicaError<P::Error>> {
    let receipt = transport.receipt().await.map_err(ReplicaError::Peer)?;
    check(peer)?;
    if let Some(error) = transport.failure_probe()() {
        return Err(ReplicaError::Peer(error));
    }
    Ok(receipt)
}

/// The limits of a session that carries a replica. A direct peer validates an upload as a
/// whole, so it arrives in one session that holds the complete replica.
fn session_config(direct: bool) -> SessionConfig {
    if direct {
        SessionConfig {
            max_session_bytes: MAX_REPLICA_BYTES,
            max_working_set_bytes: MAX_REPLICA_BYTES,
            ..SessionConfig::default()
        }
    } else {
        SessionConfig::default()
    }
}

/// Sends `stage` as an upload or a compare publication.
async fn send_stage<P: HistoryReplicaPeer>(
    stage: &Database,
    peer: &P,
    id: &str,
    intent: ReplicaIntent,
    direct: bool,
) -> Result<Option<String>, ReplicaError<P::Error>> {
    let mut transport = open(peer, id, intent).await?;
    let failure = transport.failure_probe();
    let result = stage
        .history_session()
        .exchange(
            &mut transport,
            &session_config(direct),
            SyncRole::Initiator,
            move || {
                ready(activity(peer).and_then(|()| {
                    if failure().is_some() {
                        Err("SQL replica transport failed".into())
                    } else {
                        Ok(())
                    }
                }))
            },
        )
        .await;
    if let Err(error) = result {
        return Err(ReplicaError::Peer(transport.exchange_error(error)));
    }
    Ok(acknowledge(peer, &transport).await?.cursor)
}

/// Row history that one upload session carries, well inside its byte budget.
const UPLOAD_PART_BYTES: usize = 32 * 1024 * 1024;

/// Splits an upload into sessions. Each part repeats the catalog that describes its rows.
/// A direct peer takes one part.
fn upload_parts(units: Vec<SyncStateUnit>, direct: bool) -> Vec<Vec<SyncStateUnit>> {
    if direct {
        return vec![units];
    }
    let (catalog, rows): (Vec<_>, Vec<_>) = units.into_iter().partition(|unit| {
        let SyncKey::Row { table, .. } = &unit.key;
        engine::catalog_table_for_storage(table).is_some()
    });
    let mut parts = Vec::new();
    let mut part = catalog.clone();
    let mut bytes = 0;
    for unit in rows {
        let size = unit.state.len() + unit.metadata.len();
        if bytes > 0 && bytes + size > UPLOAD_PART_BYTES {
            parts.push(replace(&mut part, catalog.clone()));
            bytes = 0;
        }
        bytes += size;
        part.push(unit);
    }
    parts.push(part);
    parts
}

fn manifest_of(units: &[SyncStateUnit]) -> impl Iterator<Item = (SyncKey, history::StateDigest)> {
    units.iter().map(|unit| (unit.key.clone(), unit.digest))
}

/// A peer's changes, its snapshot revision, and its position in its change history.
struct Pulled {
    delta: RemoteDelta,
    pinned: HistoryRevision,
    cursor: Option<String>,
    revisions: DeltaRevisions,
}

/// Passes that catch up with a written source before the next sync round takes over.
const PULL_PASSES: usize = 16;

/// One pass over the peer's rows: its revision and position at the first session, and whether
/// a later session saw another revision.
struct Pass {
    pinned: HistoryRevision,
    cursor: Option<String>,
    moved: bool,
}

/// Pulls every page of one pass into `delta`.
async fn pull_pass<P: HistoryReplicaPeer>(
    database: &Database,
    peer: &P,
    id: &str,
    since: Option<&str>,
    agreed: Option<HistoryRevision>,
    selection: Option<&SyncSelection>,
    delta: &mut RemoteDelta,
) -> Result<Pass, ReplicaError<P::Error>> {
    let mut position = RangeCursor::new("", "", "pull");
    let mut pass: Option<Pass> = None;
    while !position.complete {
        let intent = ReplicaIntent::Pull {
            since: since.map(Into::into),
            agreed,
        };
        let previous = position.next_after.clone();
        let mut transport = open(peer, id, intent).await?;
        if let Err(error) = database
            .pull_delta(&mut transport, selection.cloned(), &mut position, delta)
            .await
        {
            return Err(ReplicaError::Peer(transport.exchange_error(error)));
        }
        let receipt = acknowledge(peer, &transport).await?;
        let revision = receipt
            .revision
            .ok_or(ReplicaError::Protocol("Missing SQL snapshot revision"))?;
        match &mut pass {
            Some(pass) => pass.moved |= pass.pinned != revision,
            None => {
                pass = Some(Pass {
                    pinned: revision,
                    cursor: receipt.cursor,
                    moved: false,
                });
            }
        }
        if !position.complete && !advanced(previous.as_ref(), position.next_after.as_ref()) {
            return Err(ReplicaError::Protocol("SQL pull position did not advance"));
        }
        if delta_bytes(delta) > MAX_REPLICA_BYTES {
            return Err(ReplicaError::Protocol(
                "SQL delta exceeds the replica limit",
            ));
        }
    }
    pass.ok_or(ReplicaError::Protocol("Missing SQL snapshot"))
}

fn advanced(previous: Option<&SyncKey>, next: Option<&SyncKey>) -> bool {
    next.is_some_and(|next| {
        previous.is_none_or(|previous| history::canonical_key_cmp(previous, next).is_lt())
    })
}

fn delta_bytes(delta: &RemoteDelta) -> usize {
    delta
        .units
        .values()
        .map(|unit| unit.state.len().saturating_add(unit.metadata.len()))
        .fold(0, usize::saturating_add)
}

/// Pulls the rows that differ from the peer. With a checkpoint, only the rows that either
/// side changed since are compared. A source that is written between sessions keeps the
/// pages already pulled: the next pass compares the rows it changed since the last one began.
async fn pull_once<P: HistoryReplicaPeer>(
    database: &Database,
    peer: &P,
    id: &str,
    checkpoint: Option<&Checkpoint>,
    local: &Manifest,
) -> Result<Pulled, ReplicaError<P::Error>> {
    let mut selection = checkpoint.map(|checkpoint| checkpoint.selection(local));
    let mut since = checkpoint.and_then(|checkpoint| checkpoint.cursor.clone());
    let agreed = checkpoint.map(Checkpoint::revision);
    let mut delta = RemoteDelta::default();
    for _ in 0..PULL_PASSES {
        let pass = pull_pass(
            database,
            peer,
            id,
            since.as_deref(),
            agreed,
            selection.as_ref(),
            &mut delta,
        )
        .await?;
        if !pass.moved {
            let revisions = database.delta_revisions(&delta).await?;
            return Ok(Pulled {
                delta,
                pinned: pass.pinned,
                cursor: pass.cursor,
                revisions,
            });
        }
        // Without a position the peer cannot say which rows changed.
        let Some(cursor) = pass.cursor else {
            break;
        };
        since = Some(cursor);
        selection = Some(SyncSelection::Selected {
            tables: Vec::new(),
            rows: Vec::new(),
        });
    }
    Err(ReplicaError::Protocol(
        "SQL destination changed during a paged pull",
    ))
}

/// Pulls repeated because of local writes before the next sync round takes over.
const PULL_ATTEMPTS: usize = 4;

async fn pull<P: HistoryReplicaPeer>(
    database: &Database,
    peer: &P,
    id: &str,
    mut checkpoint: Option<&Checkpoint>,
) -> Result<Pulled, ReplicaError<P::Error>> {
    let mut attempts = 0;
    loop {
        let local = database.manifest().await.map_err(from_engine)?;
        let pulled = pull_once(database, peer, id, checkpoint, &local).await?;
        if pulled.revisions.remote == pulled.pinned {
            return Ok(pulled);
        }
        if pulled.revisions.local != revision_of(&local) {
            // The delta describes the peer relative to rows that a local write has changed.
            attempts += 1;
            if attempts == PULL_ATTEMPTS {
                return Err(ReplicaError::Publication(SyncError::DestinationChanged));
            }
        } else if checkpoint.take().is_none() {
            return Err(ReplicaError::Protocol(
                "SQL snapshot did not match its pinned revision",
            ));
        }
        // Otherwise the checkpoint no longer describes the peer and misses rows. Compare everything.
    }
}

/// Applies the record policy and the validator to a complete history that needs no
/// reconciliation.
async fn admit<P, V, F>(
    history: &Database,
    revision: HistoryRevision,
    records: &[HistoryRecord<'_>],
    validate: &V,
) -> Result<(), ReplicaError<P::Error>>
where
    P: HistoryReplicaPeer,
    V: Fn(Database) -> F,
    F: Future<Output = Result<(), P::Error>>,
{
    history.stage_history(history, records).await?;
    validate(history.clone())
        .await
        .map_err(ReplicaError::Peer)?;
    if history.history_revision().await? != revision {
        return Err(ReplicaError::Protocol(
            "Validation changed the staged SQL candidate",
        ));
    }
    Ok(())
}

/// Rejects a validator that changed `view`, a candidate over `database`. The view reads through
/// to the database, so a write since its revision `local` also moves it. That is a conflict.
async fn check_validated<E>(
    database: &Database,
    local: HistoryRevision,
    view: &Database,
    revision: HistoryRevision,
) -> Result<(), ReplicaError<E>> {
    if view.history_revision().await? == revision {
        return Ok(());
    }
    if database.history_revision().await? != local {
        return Err(ReplicaError::Publication(SyncError::DestinationChanged));
    }
    Err(ReplicaError::Protocol(
        "Validation changed the staged SQL candidate",
    ))
}

/// Restores an empty replica. Nothing local needs reconciliation: the delta is the whole
/// peer history. The next round uploads what a migration of it changed.
async fn restore_pristine<P, V, F>(
    session: HistorySession<'_>,
    peer: &P,
    delta: RemoteDelta,
    records: &[HistoryRecord<'_>],
    validate: &V,
) -> Result<(), ReplicaError<P::Error>>
where
    P: HistoryReplicaPeer,
    V: Fn(Database) -> F,
    F: Future<Output = Result<(), P::Error>>,
{
    let units = delta.units.into_values().collect();
    let snapshot = StagedHistory(units).into_memory_database().await?;
    peer.migrate(snapshot.clone())
        .await
        .map_err(ReplicaError::Peer)?;
    let revision = snapshot.history_revision().await?;
    admit::<P, V, F>(&snapshot, revision, records, validate).await?;
    session
        .publish_local(
            &snapshot,
            history::history_revision(&[]),
            revision,
            None,
            || activity(peer),
        )
        .await
        .map_err(ReplicaError::Publication)?;
    Ok(())
}

/// A reconciled and validated delta over the local database.
struct Candidate {
    /// The local database with the delta applied.
    view: Database,
    revision: HistoryRevision,
    /// The reconciled state of every touched row, plus the catalog.
    units: Vec<SyncStateUnit>,
}

impl Candidate {
    async fn new<P, V, F>(
        database: &Database,
        local: HistoryRevision,
        peer: &P,
        delta: &RemoteDelta,
        records: &[HistoryRecord<'_>],
        validate: &V,
    ) -> Result<Self, ReplicaError<P::Error>>
    where
        P: HistoryReplicaPeer,
        V: Fn(Database) -> F,
        F: Future<Output = Result<(), P::Error>>,
    {
        let staged = if database.schema_differs(delta).await? {
            // The runner needs every row of the peer, so this round copies both histories.
            let (copy, remote) = database.delta_copies(delta).await?;
            let remote = remote.into_memory_database().await?;
            peer.migrate(remote.clone())
                .await
                .map_err(ReplicaError::Peer)?;
            let copy = copy.into_memory_database().await?;
            copy.stage_history(&remote, records).await?
        } else {
            database.stage_delta(delta, records).await?
        };
        let units = staged.units().to_vec();
        let view = database.candidate(staged).await?;
        let revision = view.history_revision().await?;
        validate(view.clone()).await.map_err(ReplicaError::Peer)?;
        check_validated(database, local, &view, revision).await?;
        Ok(Self {
            view,
            revision,
            units,
        })
    }

    /// The rows that differ from `held`, the rows of the peer, with the catalog that
    /// describes them.
    fn upload(&self, held: &Manifest) -> Vec<SyncStateUnit> {
        self.units
            .iter()
            .filter(|unit| {
                let SyncKey::Row { table, .. } = &unit.key;
                engine::catalog_table_for_storage(table).is_some()
                    || held.get(&unit.key) != Some(&unit.digest)
            })
            .cloned()
            .collect()
    }
}

/// The exchange and acknowledgment requested from the transport adapter.
#[derive(Debug)]
pub enum ReplicaIntent {
    /// `since` is the position the peer issued with the last checkpoint, and `agreed` the
    /// revision that both replicas then held. A peer that knows neither serves every row.
    Pull {
        since: Option<String>,
        agreed: Option<HistoryRevision>,
    },
    Upload,
    Publish {
        operation: String,
        expected: HistoryRevision,
        candidate: HistoryRevision,
    },
}

/// A peer's acknowledgment.
#[derive(Debug, Default)]
pub struct ReplicaReceipt {
    /// The revision of the snapshot that a pull served.
    pub revision: Option<HistoryRevision>,
    /// The position in the peer's change history that this acknowledgment covers.
    pub cursor: Option<String>,
}

/// An error from replica reconciliation or from its transport or application callback.
#[derive(Debug)]
pub enum ReplicaError<E> {
    Storage(Error),
    Publication(SyncError<Infallible>),
    Journal(serde_json::Error),
    Protocol(&'static str),
    Ended(String),
    Peer(E),
}

impl<E> From<Error> for ReplicaError<E> {
    fn from(error: Error) -> Self {
        Self::Storage(error)
    }
}

fn activity<P: HistoryReplicaPeer>(peer: &P) -> Result<(), String> {
    if peer.active() {
        Ok(())
    } else {
        Err("SQL replica session ended".into())
    }
}

fn check<P: HistoryReplicaPeer>(peer: &P) -> Result<(), ReplicaError<P::Error>> {
    activity(peer).map_err(ReplicaError::Ended)
}

// Preserve the opaque local metadata encoding. It is not part of exported SQL history.
type Publication = (String, String, String, HistoryRevision, HistoryRevision);
// Publications whose outcome is not yet known, and the destination and login that last
// reconciled, both by scope.
type Publications = BTreeMap<String, Publication>;
type Destinations = BTreeMap<String, (String, String)>;
type Journal = (Publications, Destinations);

async fn save_journal<P: HistoryReplicaPeer>(
    database: &Database,
    peer: &P,
    previous: Option<Vec<u8>>,
    journal: &Journal,
) -> Result<Vec<u8>, ReplicaError<P::Error>> {
    let bytes = serde_json::to_vec(journal).map_err(ReplicaError::Journal)?;
    if !database
        .replace_initial_restore_tag_checked(previous, bytes.clone(), || activity(peer))
        .await?
    {
        // Another sync of this database finished first. The next round reads its journal.
        return Err(ReplicaError::Publication(SyncError::DestinationChanged));
    }
    Ok(bytes)
}

/// The destination of this round, and whether the journal supplied it.
///
/// Every round stages and validates, including one with an established destination. A reloaded
/// session holds no destination, so it reuses the one it last reconciled with.
async fn destination<P: HistoryReplicaPeer>(
    peer: &P,
    journal: &Journal,
    scope: &str,
    login: &str,
    established: Option<String>,
    pristine: bool,
) -> Result<(Option<String>, bool), ReplicaError<P::Error>> {
    let pending = journal.0.contains_key(scope);
    let remembered = journal
        .1
        .get(scope)
        .filter(|(_, owner)| established.is_none() && owner == login)
        .map(|(id, _)| id.clone());
    let reused = remembered.is_some() && !pending;
    let id = match established.or(remembered) {
        Some(id) if !pending => Some(id),
        _ => peer
            .locate(!pristine && !pending)
            .await
            .map_err(ReplicaError::Peer)?,
    };
    Ok((id, reused))
}

/// Settles the pending publication of `scope`, which only its destination and login can do.
async fn resolve_publication<P: HistoryReplicaPeer>(
    database: &Database,
    peer: &P,
    previous: Option<Vec<u8>>,
    journal: &mut Journal,
    scope: &str,
    id: &str,
    login: &str,
) -> Result<Vec<u8>, ReplicaError<P::Error>> {
    let Some(record) = journal.0.remove(scope) else {
        return Err(ReplicaError::Protocol("No SQL publication is pending"));
    };
    if record.0 != id || record.1 != login {
        return Err(ReplicaError::Protocol(
            "This session cannot resolve the pending SQL publication",
        ));
    }
    // Either outcome is terminal. Restage from current history rather than resending the candidate.
    peer.resolve(id, &record.2, record.3, record.4)
        .await
        .map_err(ReplicaError::Peer)?;
    save_journal(database, peer, previous, journal).await
}

/// Journals a publication before sending it, so that an interrupted one can be settled.
async fn send_publication<P: HistoryReplicaPeer>(
    database: &Database,
    peer: &P,
    previous: Option<Vec<u8>>,
    journal: &mut Journal,
    scope: String,
    record: Publication,
    upload: &Database,
    direct: bool,
) -> Result<(Vec<u8>, Option<String>), ReplicaError<P::Error>> {
    let (id, _, operation, expected, candidate) = record.clone();
    journal.0.insert(scope, record);
    let saved = save_journal(database, peer, previous, journal).await?;
    let cursor = send_stage(
        upload,
        peer,
        &id,
        ReplicaIntent::Publish {
            operation,
            expected,
            candidate,
        },
        direct,
    )
    .await?;
    Ok((saved, cursor))
}

/// The peer relationship that publications are journaled for.
struct Destination<'a> {
    scope: &'a str,
    id: &'a str,
    login: &'a str,
    direct: bool,
}

/// Publishes `parts` one after another over `held`, the rows the peer holds. An interrupted
/// round keeps the parts already published, so the next one sends only the rest.
async fn publish_parts<P: HistoryReplicaPeer>(
    database: &Database,
    peer: &P,
    mut previous: Option<Vec<u8>>,
    journal: &mut Journal,
    destination: &Destination<'_>,
    mut held: Manifest,
    parts: impl IntoIterator<Item = Vec<SyncStateUnit>>,
) -> Result<(Option<Vec<u8>>, Option<String>), ReplicaError<P::Error>> {
    let mut cursor = None;
    for part in parts {
        let expected = revision_of(&held);
        held.extend(manifest_of(&part));
        let candidate = revision_of(&held);
        if candidate == expected {
            continue;
        }
        let record = (
            destination.id.into(),
            destination.login.into(),
            Uuid::now_v7().to_string(),
            expected,
            candidate,
        );
        let upload = StagedHistory(part).into_memory_database().await?;
        let (saved, published) = send_publication(
            database,
            peer,
            previous,
            journal,
            destination.scope.into(),
            record,
            &upload,
            destination.direct,
        )
        .await?;
        previous = Some(saved);
        cursor = published;
    }
    Ok((previous, cursor))
}

/// Records a completed round: no publication is pending, and `id` is the destination.
async fn remember<P: HistoryReplicaPeer>(
    database: &Database,
    peer: &P,
    previous: Option<Vec<u8>>,
    mut journal: Journal,
    scope: String,
    id: String,
    login: String,
) -> Result<(), ReplicaError<P::Error>> {
    let published = journal.0.remove(&scope).is_some();
    let destination = (id, login);
    let moved = journal.1.get(&scope) != Some(&destination);
    if published || moved {
        journal.1.insert(scope, destination);
        save_journal(database, peer, previous, &journal).await?;
    }
    Ok(())
}

/// Local rebases attempted before the next sync round takes over.
const PUBLICATION_REBASES: usize = 4;

/// Publishes the candidate locally. Local writes that committed after `expected` are
/// reconciled into a new validated candidate, which the next sync round uploads.
async fn rebase_publication<P, V, F>(
    session: HistorySession<'_>,
    peer: &P,
    mut candidate: Candidate,
    mut expected: HistoryRevision,
    records: &[HistoryRecord<'_>],
    validate: &V,
) -> Result<(), ReplicaError<P::Error>>
where
    P: HistoryReplicaPeer,
    V: Fn(Database) -> F,
    F: Future<Output = Result<(), P::Error>>,
{
    let database = session.database;
    for _ in 0..=PUBLICATION_REBASES {
        match session
            .publish_local(&candidate.view, expected, candidate.revision, None, || {
                activity(peer)
            })
            .await
        {
            Ok(()) => return Ok(()),
            Err(
                SyncError::DestinationChanged | SyncError::Engine(EngineError::TransactionConflict),
            ) => {}
            Err(error) => return Err(ReplicaError::Publication(error)),
        }
        // Read the revision first, so a write during staging is detected again.
        expected = database.history_revision().await?;
        let delta = RemoteDelta {
            units: candidate
                .units
                .into_iter()
                .map(|unit| (unit.key.clone(), unit))
                .collect(),
            ..RemoteDelta::default()
        };
        candidate =
            Candidate::new::<P, V, F>(database, expected, peer, &delta, records, validate).await?;
    }
    // The next round reconciles again. Nothing is recorded as agreed.
    Err(ReplicaError::Publication(SyncError::DestinationChanged))
}

impl HistorySession<'_> {
    /// Reconciles one authorized replica, including restore, first upload and compare publication.
    /// An uncertain publication is resolved before staging again; it is never replayed.
    /// The caller schedules wakeups and validates the private candidate without changing it.
    /// # Errors
    /// Returns errors from the transport, validation, local storage, or concurrent changes.
    #[allow(
        clippy::too_many_lines,
        reason = "one round reads as one sequence: journal, pull, converge, checkpoint"
    )]
    pub async fn reconcile_replica<P, V, F>(
        self,
        peer: &P,
        scope: String,
        login: String,
        established: Option<String>,
        records: &[HistoryRecord<'_>],
        validate: V,
    ) -> Result<Option<String>, ReplicaError<P::Error>>
    where
        P: HistoryReplicaPeer,
        V: Fn(Database) -> F,
        F: Future<Output = Result<(), P::Error>>,
    {
        let database = self.database;
        let direct = matches!(self.origin, engine::CommitOrigin::LocalClient);
        check(peer)?;
        let mut previous = database.initial_restore_tag().await?;
        let mut journal: Journal = previous
            .as_deref()
            .map(serde_json::from_slice)
            .transpose()
            .map_err(ReplicaError::Journal)?
            .unwrap_or_default();
        let pending = journal.0.contains_key(&scope);
        let pristine = database.initial_restore_is_eligible().await?;
        let (id, reused) =
            destination(peer, &journal, &scope, &login, established, pristine).await?;
        check(peer)?;
        let Some(id) = id else {
            if pending {
                return Err(ReplicaError::Protocol(
                    "The pending SQL publication destination is unavailable",
                ));
            }
            return Ok(None);
        };
        if pending {
            previous = Some(
                resolve_publication(database, peer, previous, &mut journal, &scope, &id, &login)
                    .await?,
            );
        }

        let key = checkpoint_key(&["initiator", &scope]);
        let owner = checkpoint_key(&[&id, &login]);
        let checkpoint = database
            .checkpoint(&key)
            .await?
            .filter(|checkpoint| checkpoint.owned_by(&owner));
        let pulled = match pull(database, peer, &id, checkpoint.as_ref()).await {
            Ok(pulled) => pulled,
            Err(error) => {
                // The remembered destination can be gone. Locate it again on the next round.
                if reused && journal.1.remove(&scope).is_some() {
                    save_journal(database, peer, previous, &journal).await?;
                }
                return Err(error);
            }
        };
        let Pulled {
            delta,
            pinned,
            mut cursor,
            revisions,
        } = pulled;
        // The rows that both replicas hold once this round completes.
        let agreed: Manifest;
        if pinned == history::history_revision(&[]) {
            if pristine {
                return Ok(None);
            }
            let upload = database.pin_history().await?.into_memory_database().await?;
            let revision = upload.history_revision().await?;
            admit::<P, V, F>(&upload, revision, records, &validate).await?;
            agreed = upload.manifest().await.map_err(from_engine)?;
            let mut parts =
                upload_parts(upload.pin_history().await?.units().to_vec(), direct).into_iter();
            let first = parts.next().unwrap_or_default();
            let held = manifest_of(&first).collect();
            let first = StagedHistory(first).into_memory_database().await?;
            cursor = send_stage(&first, peer, &id, ReplicaIntent::Upload, direct).await?;
            let destination = Destination {
                scope: &scope,
                id: &id,
                login: &login,
                direct,
            };
            let (saved, published) = publish_parts(
                database,
                peer,
                previous,
                &mut journal,
                &destination,
                held,
                parts,
            )
            .await?;
            previous = saved;
            cursor = published.or(cursor);
        } else if pristine {
            agreed = delta
                .units
                .values()
                .map(|unit| (unit.key.clone(), unit.digest))
                .collect();
            restore_pristine(self, peer, delta, records, &validate).await?;
        } else if revisions.local != pinned {
            let candidate = Candidate::new::<P, V, F>(
                database,
                revisions.local,
                peer,
                &delta,
                records,
                &validate,
            )
            .await?;
            // The view reads through local data, so read it before a local write can land.
            agreed = candidate.view.manifest().await.map_err(from_engine)?;
            if candidate.revision != pinned {
                let destination = Destination {
                    scope: &scope,
                    id: &id,
                    login: &login,
                    direct,
                };
                let mut held = revisions.local_rows;
                held.retain(|key, _| !delta.absent.contains(key));
                held.extend(
                    delta
                        .units
                        .values()
                        .map(|unit| (unit.key.clone(), unit.digest)),
                );
                let parts = upload_parts(candidate.upload(&held), direct);
                let (saved, published) = publish_parts(
                    database,
                    peer,
                    previous,
                    &mut journal,
                    &destination,
                    held,
                    parts,
                )
                .await?;
                previous = saved;
                // Without one, the next round compares the published rows again.
                cursor = published.or(cursor);
            }
            rebase_publication(self, peer, candidate, revisions.local, records, &validate).await?;
        } else {
            agreed = revisions.local_rows;
        }
        remember(database, peer, previous, journal, scope, id.clone(), login).await?;
        let next = Checkpoint::new(owner, cursor, agreed);
        if checkpoint.as_ref() != Some(&next) {
            database.save_checkpoint(&key, &next).await?;
        }
        Ok(Some(id))
    }
}

impl HistorySession<'_> {
    /// Delivers the rows that a direct replica does not have. `peer` names it, and `agreed`
    /// is the revision it last shared with this replica.
    /// # Errors
    /// Returns errors from local history, the transport, or the caller's admission check.
    pub async fn serve_replica_snapshot<T, Q, E>(
        self,
        transport: &mut T,
        peer: &str,
        agreed: Option<HistoryRevision>,
        check: Q,
        exchange_error: impl FnOnce(SyncError<T::Error>) -> E,
    ) -> Result<HistoryRevision, ReplicaError<E>>
    where
        T: history::SyncTransport + MaybeSend,
        T::Error: Display + MaybeSend,
        Q: Fn() -> Result<(), String>,
    {
        check().map_err(ReplicaError::Ended)?;
        // IndexedDB cannot hold one snapshot across a session while the replica is written.
        // Each discovery page reads its own snapshot, and the revision follows the export, so
        // the initiator rejects a session that a concurrent write made inconsistent.
        let config = SessionConfig::default();
        let factory = history::MemorySyncStageFactory::new(config.max_session_bytes);
        let key = checkpoint_key(&["responder", peer]);
        let checkpoint = self.database.checkpoint(&key).await?;
        let selection = match checkpoint.as_ref() {
            Some(checkpoint) if agreed == Some(checkpoint.revision()) => {
                Some(checkpoint.selection(&self.database.manifest().await.map_err(from_engine)?))
            }
            _ => None,
        };
        // The initiator holds the position. A session pauses at its byte budget.
        let mut cursor = history::RangeCursor::new("", "", "pull");
        macro_rules! serve {
            ($engine:expr) => {
                history::synchronize_pull_resumable_with_stage_factory(
                    $engine,
                    transport,
                    &config,
                    SyncRole::Responder,
                    &factory,
                    selection,
                    &mut cursor,
                )
                .await
            };
        }
        match &self.database.backend {
            DatabaseBackend::InMemory(engine) => serve!(engine),
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => serve!(engine),
            #[cfg(feature = "redb")]
            DatabaseBackend::File(_) => {
                return Err(
                    from_engine(EngineError::Unsupported("expected optimistic backend")).into(),
                );
            }
        }
        .map_err(|error| ReplicaError::Peer(exchange_error(error)))?;
        let next = Checkpoint::new(
            Vec::new(),
            None,
            self.database.manifest().await.map_err(from_engine)?,
        );
        let revision = next.revision();
        check().map_err(ReplicaError::Ended)?;
        // An unfinished pull has not shared this state yet.
        if cursor.complete && checkpoint.as_ref() != Some(&next) {
            self.database.save_checkpoint(&key, &next).await?;
        }
        Ok(revision)
    }

    /// Receives an initial upload or a compare publication delta for a direct replica. The
    /// record policy and the validator see the private candidate. Changing its history
    /// invalidates the candidate.
    /// # Errors
    /// Returns an error on invalid or stale history, cancellation, or failed publication.
    pub async fn receive_replica<T, Q, V, F, E>(
        self,
        transport: &mut T,
        peer: &str,
        publication: Option<history::HistoryPublication>,
        records: &[HistoryRecord<'_>],
        check: Q,
        validate: V,
        exchange_error: impl FnOnce(SyncError<T::Error>) -> E,
    ) -> Result<(), ReplicaError<E>>
    where
        T: history::SyncTransport + MaybeSend,
        T::Error: Display + MaybeSend,
        Q: Fn() -> Result<(), String> + MaybeSend + MaybeSync,
        V: FnOnce(Database) -> F,
        F: Future<Output = Result<(), E>>,
    {
        let stage = Database::in_memory();
        stage
            .history_session()
            .exchange(
                transport,
                &session_config(true),
                history::SyncRole::Responder,
                || ready(check()),
            )
            .await
            .map_err(|error| ReplicaError::Peer(exchange_error(error)))?;
        let local = self.database.history_revision().await?;
        let candidate = if publication.is_some() {
            let delta = RemoteDelta {
                units: stage
                    .pin_history()
                    .await?
                    .units()
                    .iter()
                    .map(|unit| (unit.key.clone(), unit.clone()))
                    .collect(),
                ..RemoteDelta::default()
            };
            let staged = self.database.stage_delta(&delta, records).await?;
            self.database.candidate(staged).await?
        } else {
            stage.stage_history(&stage, records).await?;
            stage
        };
        let revision = candidate.history_revision().await?;
        validate(candidate.clone())
            .await
            .map_err(ReplicaError::Peer)?;
        check_validated(self.database, local, &candidate, revision).await?;
        let next = Checkpoint::new(
            Vec::new(),
            None,
            candidate.manifest().await.map_err(from_engine)?,
        );
        let database = self.database;
        self.for_direct_peer()
            .publish_stage(&candidate, publication, check)
            .await
            .map_err(ReplicaError::Publication)?;
        database
            .save_checkpoint(&checkpoint_key(&["responder", peer]), &next)
            .await?;
        Ok(())
    }
}
