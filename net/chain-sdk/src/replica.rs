use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::future::ready as ready_result;
use std::pin::Pin;

use ofdb_sql::Database;
#[cfg(not(target_arch = "wasm32"))]
use ofdb_sql::HistoryRecord;
use ofdb_sql::history::{
    HistoryPublication, HistoryRevision, PROTOCOL_VERSION, SessionConfig, SyncRole,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, watch};
use uuid::Uuid;

use super::ChainPeer;
use crate::replica_wire::{Control, ReplicaWire, active};
use crate::{ChainError, ChainTransport, EndpointPublicKey};

const JOURNAL_PREFIX: &[u8] = b"of-chain/sql-replica-journal\x02";
#[cfg(not(target_arch = "wasm32"))]
type Validation = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

#[cfg(target_arch = "wasm32")]
type Validation = Pin<Box<dyn Future<Output = Result<(), String>>>>;
#[cfg(target_arch = "wasm32")]
type Merge = Pin<Box<dyn Future<Output = Result<Database, String>>>>;

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
struct Binding {
    bound: bool,
    pending: Option<HistoryPublication>,
    published: Option<HistoryPublication>,
}

pub struct ReplicaScope {
    id: Uuid,
    key: [u8; 32],
}

impl ReplicaScope {
    pub fn new(
        chain: Uuid,
        protocol: &str,
        id: Uuid,
        local: EndpointPublicKey,
        peer: EndpointPublicKey,
    ) -> Self {
        let mut hash = Sha256::new();
        hash.update(JOURNAL_PREFIX);
        hash.update(chain.as_bytes());
        hash.update(id.as_bytes());
        hash.update(local);
        hash.update(peer);
        hash.update(protocol.as_bytes());
        Self {
            id,
            key: hash.finalize().into(),
        }
    }
}

struct Journal {
    previous: Option<Vec<u8>>,
    bindings: BTreeMap<[u8; 32], Binding>,
}

impl Journal {
    async fn load(database: &Database) -> Result<Self, ChainError> {
        #[cfg(not(target_arch = "wasm32"))]
        let previous = database.native_replica_tag().await.map_err(failed)?;
        #[cfg(target_arch = "wasm32")]
        let previous = database.browser_replica_tag().await.map_err(failed)?;
        let bindings = if let Some(bytes) = &previous {
            let bytes = bytes
                .strip_prefix(JOURNAL_PREFIX)
                .ok_or(ChainError::ExchangeFailed)?;
            let (bindings, rest) = postcard::take_from_bytes(bytes).map_err(failed)?;
            if !rest.is_empty() {
                return Err(ChainError::ExchangeFailed);
            }
            bindings
        } else {
            BTreeMap::new()
        };
        Ok(Self { previous, bindings })
    }

    async fn save(
        &mut self,
        session: &ReplicaSession<'_>,
        binding: Binding,
    ) -> Result<(), ChainError> {
        let next = self.encode(session, binding)?;
        let check = || active(session.approval);
        let database = &session.store.database;
        let expected = self.previous.take();
        #[cfg(not(target_arch = "wasm32"))]
        let result = database.replace_native_replica_tag(expected, next.clone(), check);
        #[cfg(target_arch = "wasm32")]
        let result = database.replace_browser_replica_tag(expected, next.clone(), check);
        if !result.await.map_err(failed)? {
            return Err(ChainError::ExchangeFailed);
        }
        self.previous = Some(next);
        Ok(())
    }

    async fn bind(&mut self, session: &ReplicaSession<'_>) -> Result<(), ChainError> {
        let mut binding = self
            .bindings
            .get(&session.scope.key)
            .copied()
            .unwrap_or_default();
        if !binding.bound {
            binding.bound = true;
            self.save(session, binding).await?;
        }
        Ok(())
    }

    fn encode(
        &mut self,
        session: &ReplicaSession<'_>,
        binding: Binding,
    ) -> Result<Vec<u8>, ChainError> {
        self.bindings.insert(session.scope.key, binding);
        let mut next = JOURNAL_PREFIX.to_vec();
        next.extend(postcard::to_allocvec(&self.bindings).map_err(failed)?);
        Ok(next)
    }
}

pub struct ValidatedSql {
    database: Database,
    #[cfg(not(target_arch = "wasm32"))]
    records: &'static [HistoryRecord<'static>],
    #[cfg(target_arch = "wasm32")]
    merge: Box<dyn Fn(Database, Database) -> Merge>,
    #[cfg(target_arch = "wasm32")]
    validate: Box<dyn Fn(Database) -> Validation>,
    #[cfg(not(target_arch = "wasm32"))]
    validate: Box<dyn Fn(Database) -> Validation + Send + Sync>,
    session: Mutex<()>,
}

impl ValidatedSql {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new<F, U>(
        database: Database,
        records: &'static [HistoryRecord<'static>],
        validate: F,
    ) -> Self
    where
        F: Fn(Database) -> U + Send + Sync + 'static,
        U: Future<Output = Result<(), String>> + Send + 'static,
    {
        Self {
            database,
            records,
            validate: Box::new(move |db| Box::pin(validate(db))),
            session: Mutex::new(()),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn new<F, U, G, V>(database: Database, merge: G, validate: F) -> Self
    where
        F: Fn(Database) -> U + 'static,
        U: Future<Output = Result<(), String>> + 'static,
        G: Fn(Database, Database) -> V + 'static,
        V: Future<Output = Result<Database, String>> + 'static,
    {
        Self {
            database,
            merge: Box::new(move |a, b| Box::pin(merge(a, b))),
            validate: Box::new(move |db| Box::pin(validate(db))),
            session: Mutex::new(()),
        }
    }

    pub async fn exchange<T: ChainTransport>(
        &self,
        wire: &mut T,
        approval: &watch::Receiver<()>,
        role: SyncRole,
        scope: ReplicaScope,
    ) -> Result<(), ChainError> {
        let _session = self.session.try_lock().map_err(|_error| ChainError::Busy)?;
        let mut wire = ReplicaWire::new(wire, approval);
        let attach = Control::Attach(scope.id, PROTOCOL_VERSION);
        if role == SyncRole::Initiator {
            wire.send_control(&attach).await?;
        }
        wire.expect(attach).await?;
        if role == SyncRole::Responder {
            wire.send_control(&Control::Attach(scope.id, PROTOCOL_VERSION))
                .await?;
        }
        let mut journal = Journal::load(&self.database).await?;
        let binding = journal
            .bindings
            .get(&scope.key)
            .copied()
            .unwrap_or_default();
        let session = ReplicaSession {
            store: self,
            scope,
            approval,
            config: SessionConfig::default(),
        };
        if session
            .negotiate(&mut wire, &mut journal, binding, role)
            .await?
        {
            #[cfg(not(target_arch = "wasm32"))]
            return session.routine(&mut wire, role).await;
            #[cfg(target_arch = "wasm32")]
            return Err(ChainError::Denied);
        }
        if role == SyncRole::Initiator {
            session.initiate(&mut wire, &mut journal).await
        } else {
            session.respond(&mut wire, &mut journal).await
        }
    }
}

struct ReplicaSession<'a> {
    store: &'a ValidatedSql,
    scope: ReplicaScope,
    approval: &'a watch::Receiver<()>,
    config: SessionConfig,
}

impl ReplicaSession<'_> {
    async fn negotiate<T: ChainTransport>(
        &self,
        wire: &mut ReplicaWire<'_, T>,
        journal: &mut Journal,
        binding: Binding,
        role: SyncRole,
    ) -> Result<bool, ChainError> {
        // Browser exchanges always use the record policy, even after binding.
        let ready = !cfg!(target_arch = "wasm32") && binding.bound && binding.pending.is_none();
        if role == SyncRole::Initiator {
            wire.send_control(&Control::Start {
                bound: ready,
                pending: binding.pending,
            })
            .await?;
            if let Some(expected) = binding.pending {
                let Control::Resolved(actual, _) = wire.control().await? else {
                    return Err(ChainError::Denied);
                };
                if actual != expected {
                    return Err(ChainError::Denied);
                }
                // Either terminal result requires fresh snapshots. Never replay a candidate.
                journal.save(self, Binding::default()).await?;
            }
            let Control::Routine(routine) = wire.control().await? else {
                return Err(ChainError::Denied);
            };
            if routine && !ready {
                return Err(ChainError::Denied);
            }
            Ok(routine)
        } else {
            let Control::Start { bound, pending } = wire.control().await? else {
                return Err(ChainError::Denied);
            };
            if let Some(publication) = pending {
                // Unknown operations never mutate storage. A new session uses a fresh
                // responder-issued operation, so an abandoned operation cannot be replayed.
                let published = binding.published == Some(publication);
                wire.send_control(&Control::Resolved(publication, published))
                    .await?;
            }
            let routine = ready && bound && pending.is_none();
            wire.send_control(&Control::Routine(routine)).await?;
            Ok(routine)
        }
    }

    async fn pin(&self) -> Result<(Database, HistoryRevision), ChainError> {
        #[cfg(not(target_arch = "wasm32"))]
        let result = self.store.database.pin_native_replica();
        #[cfg(target_arch = "wasm32")]
        let result = self.store.database.pin_browser_replica();
        result.await.map_err(failed)
    }

    async fn merge(&self, local: Database, remote: Database) -> Result<Database, ChainError> {
        #[cfg(target_arch = "wasm32")]
        return (self.store.merge)(local, remote).await.map_err(failed);
        #[cfg(not(target_arch = "wasm32"))]
        local
            .stage_history(&remote, self.store.records)
            .await
            .map_err(failed)?
            .into_memory_database()
            .await
            .map_err(failed)
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn routine<T: ChainTransport>(
        &self,
        wire: &mut ReplicaWire<'_, T>,
        role: SyncRole,
    ) -> Result<(), ChainError> {
        // The history protocol writes only to the detached copy. This also fences the final
        // native write when revocation lands after SQL's existing batch admission check.
        let (stage, local) = self.pin().await?;
        stage
            .exchange_resource_history(wire, &self.config, role, || ready_result(self.active()))
            .await
            .map_err(failed)?;
        let candidate = stage.history_revision().await.map_err(failed)?;
        if local != candidate {
            self.publish(&stage, local, candidate).await?;
        }
        Ok(())
    }

    async fn initiate<T: ChainTransport>(
        &self,
        wire: &mut ReplicaWire<'_, T>,
        journal: &mut Journal,
    ) -> Result<(), ChainError> {
        let (local, local_revision) = self.pin().await?;
        let Control::Pinned(operation, expected) = wire.control().await? else {
            return Err(ChainError::Denied);
        };
        let remote = self.pull(wire).await?;
        let remote_empty = self.inspect(&remote, expected).await?;
        let local_empty = local.initial_restore_is_eligible().await.map_err(failed)?;
        if remote_empty && local_empty {
            return wire.send_control(&Control::Empty).await;
        }
        let candidate = if local_empty || local_revision == expected {
            remote
        } else if remote_empty {
            local
        } else {
            self.merge(local, remote).await?
        };
        let revision = candidate.history_revision().await.map_err(failed)?;
        self.validate(&candidate, revision).await?;
        if revision == expected {
            wire.send_control(&Control::Unchanged).await?;
            wire.expect(Control::Unchanged).await?;
            self.publish(&candidate, local_revision, revision).await?;
            return journal.bind(self).await;
        }
        let publication = HistoryPublication {
            operation,
            expected,
            candidate: revision,
        };
        journal
            .save(
                self,
                Binding {
                    bound: false,
                    pending: Some(publication),
                    published: None,
                },
            )
            .await?;
        wire.send_control(&Control::Publish(publication)).await?;
        candidate
            .transfer_replica_snapshot(wire, &self.config, SyncRole::Responder)
            .await
            .map_err(failed)?;
        wire.expect(Control::Prepared(publication)).await?;
        if self
            .store
            .database
            .history_revision()
            .await
            .map_err(failed)?
            != local_revision
        {
            return Err(ChainError::ExchangeFailed);
        }
        wire.send_control(&Control::Commit(publication)).await?;
        wire.expect(Control::Published(publication)).await?;
        self.publish(&candidate, local_revision, revision).await?;
        journal
            .save(
                self,
                Binding {
                    bound: true,
                    pending: None,
                    published: None,
                },
            )
            .await
    }

    async fn respond<T: ChainTransport>(
        &self,
        wire: &mut ReplicaWire<'_, T>,
        journal: &mut Journal,
    ) -> Result<(), ChainError> {
        let (snapshot, revision) = self.pin().await?;
        let empty = snapshot
            .initial_restore_is_eligible()
            .await
            .map_err(failed)?;
        #[cfg(target_arch = "wasm32")]
        if !empty {
            self.validate(&snapshot, revision).await?;
        }
        let operation = Uuid::new_v4();
        wire.send_control(&Control::Pinned(operation, revision))
            .await?;
        snapshot
            .transfer_replica_snapshot(wire, &self.config, SyncRole::Responder)
            .await
            .map_err(failed)?;
        let publication = match wire.control().await? {
            Control::Empty if empty => return Ok(()),
            Control::Unchanged if !empty => {
                #[cfg(not(target_arch = "wasm32"))]
                self.validate(&snapshot, revision).await?;
                if self
                    .store
                    .database
                    .history_revision()
                    .await
                    .map_err(failed)?
                    != revision
                {
                    return Err(ChainError::ExchangeFailed);
                }
                journal.bind(self).await?;
                return wire.send_control(&Control::Unchanged).await;
            }
            Control::Publish(spec)
                if spec.operation == operation
                    && spec.expected == revision
                    && spec.candidate != revision =>
            {
                spec
            }
            _ => return Err(ChainError::Denied),
        };
        let candidate = self.pull(wire).await?;
        self.validate(&candidate, publication.candidate).await?;
        wire.send_control(&Control::Prepared(publication)).await?;
        wire.expect(Control::Commit(publication)).await?;
        let next = journal.encode(
            self,
            Binding {
                bound: true,
                pending: None,
                published: Some(publication),
            },
        )?;
        let database = &self.store.database;
        let revisions = (revision, publication.candidate);
        let previous = journal.previous.take();
        #[cfg(not(target_arch = "wasm32"))]
        let result =
            database.publish_tagged_native_replica(&candidate, revisions, previous, next, || {
                self.active()
            });
        #[cfg(target_arch = "wasm32")]
        let result =
            database.publish_tagged_browser_replica(&candidate, revisions, previous, next, || {
                self.active()
            });
        result.await.map_err(failed)?;
        wire.send_control(&Control::Published(publication)).await
    }

    async fn pull<T: ChainTransport>(
        &self,
        wire: &mut ReplicaWire<'_, T>,
    ) -> Result<Database, ChainError> {
        let snapshot = Database::in_memory();
        snapshot
            .transfer_replica_snapshot(wire, &self.config, SyncRole::Initiator)
            .await
            .map_err(failed)?;
        Ok(snapshot)
    }

    async fn inspect(
        &self,
        snapshot: &Database,
        revision: HistoryRevision,
    ) -> Result<bool, ChainError> {
        if snapshot.history_revision().await.map_err(failed)? != revision {
            return Err(ChainError::ExchangeFailed);
        }
        let empty = snapshot
            .initial_restore_is_eligible()
            .await
            .map_err(failed)?;
        if !empty {
            self.validate(snapshot, revision).await?;
        }
        Ok(empty)
    }

    async fn validate(
        &self,
        candidate: &Database,
        expected: HistoryRevision,
    ) -> Result<(), ChainError> {
        if candidate.history_revision().await.map_err(failed)? != expected {
            return Err(ChainError::ExchangeFailed);
        }
        (self.store.validate)(candidate.clone())
            .await
            .map_err(failed)?;
        if candidate.history_revision().await.map_err(failed)? != expected {
            return Err(ChainError::ExchangeFailed);
        }
        self.active().map_err(failed)
    }

    fn active(&self) -> Result<(), String> {
        active(self.approval)?;
        #[cfg(not(target_arch = "wasm32"))]
        let result = self.store.database.check_native_replica();
        #[cfg(target_arch = "wasm32")]
        let result = self.store.database.check_browser_replica();
        result.map_err(|error| error.to_string())
    }

    async fn publish(
        &self,
        candidate: &Database,
        expected: HistoryRevision,
        revision: HistoryRevision,
    ) -> Result<(), ChainError> {
        if expected == revision {
            return self.active().map_err(failed);
        }
        #[cfg(target_arch = "wasm32")]
        return self
            .store
            .database
            .publish_local_history(candidate, expected, revision, None, || self.active())
            .await
            .map_err(failed);
        #[cfg(not(target_arch = "wasm32"))]
        self.store
            .database
            .publish_native_replica(candidate, expected, revision, None, || {
                active(self.approval)
            })
            .await
            .map_err(failed)
    }
}

fn failed<E>(_: E) -> ChainError {
    ChainError::ExchangeFailed
}

#[cfg(not(target_arch = "wasm32"))]
impl ChainPeer {
    /// Registers a dedicated native database for application-validated introduction and merge.
    /// Use a pristine database for a missing store. Reserve this database's replica metadata
    /// for this registration. Change the application protocol when changing its trust policy.
    /// The validator receives an isolated candidate, never the live database.
    ///
    /// # Errors
    /// Rejects duplicate IDs or a database that is not an available dedicated native replica.
    pub fn register_validated_sql<F, U>(
        &mut self,
        id: Uuid,
        database: Database,
        records: &'static [HistoryRecord<'static>],
        validate: F,
    ) -> Result<(), ChainError>
    where
        F: Fn(Database) -> U + Send + Sync + 'static,
        U: Future<Output = Result<(), String>> + Send + 'static,
    {
        if self.stores.contains_key(&id) || self.replicas.contains_key(&id) {
            return Err(ChainError::InvalidRegistration);
        }
        database
            .check_native_replica()
            .map_err(|_error| ChainError::InvalidRegistration)?;
        self.replicas
            .insert(id, ValidatedSql::new(database, records, validate));
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
impl ChainPeer {
    /// Registers a browser SQL replica with application-owned merge and validation.
    /// # Errors
    /// Rejects duplicate registrations and non-persistent browser databases.
    pub fn register_validated_sql<F, U, G, V>(
        &mut self,
        id: Uuid,
        database: Database,
        merge: G,
        validate: F,
    ) -> Result<(), ChainError>
    where
        F: Fn(Database) -> U + 'static,
        U: Future<Output = Result<(), String>> + 'static,
        G: Fn(Database, Database) -> V + 'static,
        V: Future<Output = Result<Database, String>> + 'static,
    {
        if self.stores.contains_key(&id) || self.replicas.contains_key(&id) {
            return Err(ChainError::InvalidRegistration);
        }
        database
            .check_browser_replica()
            .map_err(|_error| ChainError::InvalidRegistration)?;
        self.replicas
            .insert(id, ValidatedSql::new(database, merge, validate));
        Ok(())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "replica_tests.rs"]
mod tests;
