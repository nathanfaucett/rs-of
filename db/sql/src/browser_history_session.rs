use core::convert::Infallible;
use std::collections::BTreeMap;

use history::{HistoryRevision, SessionConfig, SyncError, SyncRole, SyncTransport};

use super::{Database, HistoryRecord, HistorySession};
use crate::{Error, Uuid};

/// Transport operations for an authorized browser SQL replica.
#[allow(async_fn_in_trait, reason = "browser adapters are local to one worker")]
pub trait HistoryReplicaPeer {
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
}

/// An admitted connection with a separate acknowledgment from the peer.
#[allow(async_fn_in_trait, reason = "browser adapters are local to one worker")]
pub trait HistoryReplicaChannel: SyncTransport<Error: core::fmt::Display> {
    type PeerError;

    /// Supplies a detached failure check for staged applies during the exchange.
    fn failure_probe(&self) -> impl Fn() -> Option<Self::PeerError> + use<Self>;
    fn exchange_error(&mut self, error: SyncError<Self::Error>) -> Self::PeerError;
    /// Waits for the intent's acknowledgment. Pull returns its snapshot revision.
    /// For compare the adapter verifies the exact publication tuple.
    async fn receipt(&self) -> Result<Option<HistoryRevision>, Self::PeerError>;
}

async fn exchange<P: HistoryReplicaPeer>(
    database: &Database,
    peer: &P,
    id: &str,
    intent: ReplicaIntent,
) -> Result<Option<HistoryRevision>, ReplicaError<P::Error>> {
    check(peer)?;
    let mut transport = peer.open(id, intent).await.map_err(ReplicaError::Peer)?;
    let failure = transport.failure_probe();
    let result = database
        .history_session()
        .exchange(
            &mut transport,
            &SessionConfig::default(),
            SyncRole::Initiator,
            || {
                core::future::ready(activity(peer).and_then(|()| {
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
    let receipt = transport.receipt().await.map_err(ReplicaError::Peer)?;
    check(peer)?;
    if let Some(error) = failure() {
        return Err(ReplicaError::Peer(error));
    }
    Ok(receipt)
}

/// The exchange and acknowledgment requested from the transport adapter.
#[derive(Debug)]
pub enum ReplicaIntent {
    Pull,
    Upload,
    Publish {
        operation: String,
        expected: HistoryRevision,
        candidate: HistoryRevision,
    },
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
type Journal = BTreeMap<String, Publication>;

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
        return Err(ReplicaError::Protocol(
            "Another SQL sync changed the publication journal",
        ));
    }
    Ok(bytes)
}

/// Local rebases attempted before the next sync round takes over.
const PUBLICATION_REBASES: usize = 4;

/// Publishes the candidate locally. Local writes that committed after `expected` are
/// reconciled into a new validated candidate, which the next sync round uploads.
async fn rebase_publication<P, V, F>(
    database: &Database,
    peer: &P,
    mut candidate: Database,
    mut expected: HistoryRevision,
    mut revision: HistoryRevision,
    records: &[HistoryRecord<'_>],
    validate: V,
) -> Result<(), ReplicaError<P::Error>>
where
    P: HistoryReplicaPeer,
    V: Fn(Database) -> F,
    F: Future<Output = Result<(), P::Error>>,
{
    for _ in 0..=PUBLICATION_REBASES {
        match database
            .history_session()
            .publish_local(&candidate, expected, revision, None, || activity(peer))
            .await
        {
            Ok(()) => break,
            Err(
                SyncError::DestinationChanged
                | SyncError::Engine(engine::EngineError::TransactionConflict),
            ) => {}
            Err(error) => return Err(ReplicaError::Publication(error)),
        }
        // Read the revision first, so a write during staging is detected again.
        expected = database.history_revision().await?;
        candidate = database
            .stage_history(&candidate, records)
            .await?
            .into_memory_database()
            .await?;
        revision = candidate.history_revision().await?;
        validate(candidate.clone())
            .await
            .map_err(ReplicaError::Peer)?;
    }
    Ok(())
}

impl HistorySession<'_> {
    /// Reconciles one authorized replica, including restore, first upload and compare publication.
    /// An uncertain publication is resolved before staging again; it is never replayed.
    /// The caller schedules wakeups and validates the private candidate without changing it.
    /// # Errors
    /// Returns errors from the transport, validation, local storage, or concurrent changes.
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
        check(peer)?;
        let mut previous = database.initial_restore_tag().await?;
        let mut journal: Journal = previous
            .as_deref()
            .map(serde_json::from_slice)
            .transpose()
            .map_err(ReplicaError::Journal)?
            .unwrap_or_default();
        let pending = journal.get(&scope);
        let pristine = database.initial_restore_is_eligible().await?;
        // Every round stages and validates, including one with an established destination.
        let id = match established {
            Some(id) if pending.is_none() => Some(id),
            _ => peer
                .locate(!pristine && pending.is_none())
                .await
                .map_err(ReplicaError::Peer)?,
        };
        check(peer)?;
        let Some(id) = id else {
            if pending.is_some() {
                return Err(ReplicaError::Protocol(
                    "The pending SQL publication destination is unavailable",
                ));
            }
            return Ok(None);
        };
        if let Some(record) = pending {
            if record.0 != id || record.1 != login {
                return Err(ReplicaError::Protocol(
                    "This session cannot resolve the pending SQL publication",
                ));
            }
            // Either outcome is terminal. Restage from current history rather than resending the candidate.
            peer.resolve(&id, &record.2, record.3, record.4)
                .await
                .map_err(ReplicaError::Peer)?;
            journal.remove(&scope);
            previous = Some(save_journal(database, peer, previous, &journal).await?);
        }

        let snapshot = Database::in_memory();
        let local = if pristine {
            history::history_revision(&[])
        } else {
            database.history_revision().await?
        };
        let pinned = exchange(&snapshot, peer, &id, ReplicaIntent::Pull).await?;
        let pinned = pinned.ok_or(ReplicaError::Protocol("Missing SQL snapshot revision"))?;
        if snapshot.initial_restore_is_eligible().await? {
            if snapshot.history_revision().await? != pinned {
                return Err(ReplicaError::Protocol(
                    "SQL snapshot did not match its pinned revision",
                ));
            }
            if pristine {
                return Ok(None);
            }
            let upload = database.pin_history().await?.into_memory_database().await?;
            exchange(&upload, peer, &id, ReplicaIntent::Upload).await?;
            return Ok(Some(id));
        }
        validate(snapshot.clone())
            .await
            .map_err(ReplicaError::Peer)?;
        let remote = snapshot.history_revision().await?;
        if remote != pinned {
            return Err(ReplicaError::Protocol(
                "SQL snapshot validation changed the pinned revision",
            ));
        }
        if local == remote {
            return Ok(Some(id));
        }
        let (candidate, revision) = if pristine {
            (snapshot, remote)
        } else {
            let staged = database
                .stage_history(&snapshot, records)
                .await?
                .into_memory_database()
                .await?;
            let revision = staged.history_revision().await?;
            validate(staged.clone()).await.map_err(ReplicaError::Peer)?;
            if staged.history_revision().await? != revision {
                return Err(ReplicaError::Protocol(
                    "Validation changed the staged SQL candidate",
                ));
            }
            (staged, revision)
        };
        if revision != remote {
            let record = (
                id.clone(),
                login,
                Uuid::now_v7().to_string(),
                remote,
                revision,
            );
            let operation = record.2.clone();
            journal.insert(scope.clone(), record);
            previous = Some(save_journal(database, peer, previous, &journal).await?);
            exchange(
                &candidate,
                peer,
                &id,
                ReplicaIntent::Publish {
                    operation,
                    expected: remote,
                    candidate: revision,
                },
            )
            .await?;
        }
        rebase_publication(
            database, peer, candidate, local, revision, records, validate,
        )
        .await?;
        if journal.remove(&scope).is_some() {
            save_journal(database, peer, previous, &journal).await?;
        }
        Ok(Some(id))
    }
}

impl HistorySession<'_> {
    /// Delivers one pinned snapshot to a direct replica using SQL v9.
    /// # Errors
    /// Returns errors from local history, the transport, or the caller's admission check.
    pub async fn serve_replica_snapshot<T, Q, E>(
        self,
        transport: &mut T,
        check: Q,
        exchange_error: impl FnOnce(SyncError<T::Error>) -> E,
    ) -> Result<HistoryRevision, ReplicaError<E>>
    where
        T: history::SyncTransport,
        T::Error: core::fmt::Display,
        Q: Fn() -> Result<(), String>,
    {
        let stage = self
            .database
            .pin_history()
            .await?
            .into_memory_database()
            .await?;
        let revision = stage.history_revision().await?;
        stage
            .history_session()
            .exchange(
                transport,
                &history::SessionConfig::default(),
                history::SyncRole::Responder,
                || core::future::ready(check()),
            )
            .await
            .map_err(|error| ReplicaError::Peer(exchange_error(error)))?;
        Ok(revision)
    }

    /// Receives an initial upload or compare publication for a direct replica. Only the
    /// validator sees the private stage. Changing its history invalidates the candidate.
    /// # Errors
    /// Returns an error on invalid or stale history, cancellation, or failed publication.
    pub async fn receive_replica<T, Q, V, F, E>(
        self,
        transport: &mut T,
        publication: Option<history::HistoryPublication>,
        check: Q,
        validate: V,
        exchange_error: impl FnOnce(SyncError<T::Error>) -> E,
    ) -> Result<(), ReplicaError<E>>
    where
        T: history::SyncTransport,
        T::Error: core::fmt::Display,
        Q: Fn() -> Result<(), String>,
        V: FnOnce(Database) -> F,
        F: Future<Output = Result<(), E>>,
    {
        let stage = Database::in_memory();
        stage
            .history_session()
            .exchange(
                transport,
                &history::SessionConfig::default(),
                history::SyncRole::Responder,
                || core::future::ready(check()),
            )
            .await
            .map_err(|error| ReplicaError::Peer(exchange_error(error)))?;
        let revision = stage.history_revision().await?;
        validate(stage.clone()).await.map_err(ReplicaError::Peer)?;
        if stage.history_revision().await? != revision {
            return Err(ReplicaError::Protocol(
                "Validation changed the staged SQL candidate",
            ));
        }
        self.publish_stage(&stage, publication, check)
            .await
            .map_err(ReplicaError::Publication)
    }
}
