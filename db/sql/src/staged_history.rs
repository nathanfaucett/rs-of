use core::{cmp::Ordering, convert::Infallible, fmt, future::ready};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use engine::{
    Engine, EngineError, InMemoryKernel, MutationSummary, RowCodec, RowMutation, RowReconciler,
    TableStateView, Uuid, catalog_table_for_storage,
};
use engine_automerge::AutomergeRowCodec;
use history::{
    HistoryRevision, RemoteDelta, SessionConfig, SyncError, SyncKey, SyncStateUnit, SyncTransport,
    export_sync_state_bounded_for, export_sync_state_keys_for, history_revision_from_digests,
    sync_manifest_for,
};
use platform::MaybeSend;
use schema::{IndexSchema, TableSchema};
use value::Value;

use super::{Database, DatabaseBackend, HistorySession, conflict_stage};
use crate::Error;
use crate::error::from_engine;

/// Runs `operation` with the engine of any backend.
macro_rules! with_engine {
    ($database:expr, |$engine:ident| $operation:expr) => {
        match &$database.backend {
            DatabaseBackend::InMemory($engine) => $operation,
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb($engine) => $operation,
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => {
                let guard = resource.read().await.map_err(EngineError::custom)?;
                let $engine = &*guard;
                let result = $operation;
                drop(guard);
                result
            }
        }
    };
}

/// A table whose sole primary key is its application record identity.
///
/// `envelope` lists the non-key columns that must come from one live source row together.
/// Include all fields needed to interpret or authenticate the encrypted value, not only ciphertext.
#[derive(Clone, Copy, Debug)]
pub struct HistoryRecord<'a> {
    pub table: &'a str,
    pub identity: &'a str,
    /// Additional non-null columns whose values must never change (for example, a vault ID).
    pub stable: &'a [&'a str],
    pub envelope: &'a [&'a str],
    /// Empty to reject split conflicts. Otherwise the first field selects the unique source
    /// with the canonical value. These fields must be written together in each live source.
    /// All envelope fields, including any companions outside this list, come from that source.
    pub resolve_by: &'a [&'a str],
}

/// An immutable, private reconciliation result. It is not a publication token.
pub struct StagedHistory(pub(super) Vec<SyncStateUnit>);

impl fmt::Debug for StagedHistory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StagedHistory")
            .field("unit_count", &self.0.len())
            .finish()
    }
}

impl StagedHistory {
    /// Returns reconciled catalog and row history, including retained tombstones.
    #[must_use]
    pub fn units(&self) -> &[SyncStateUnit] {
        &self.0
    }

    /// Reopens the candidate in a new, disposable in-memory database for application checks.
    /// It has no binding and cannot change either captured source.
    ///
    /// # Errors
    ///
    /// Returns an error if the candidate cannot be materialized.
    pub async fn into_memory_database(self) -> Result<Database, Error> {
        self.apply(InMemoryKernel::new()).await
    }

    async fn apply(self, kernel: InMemoryKernel) -> Result<Database, Error> {
        let engine = Engine::new(kernel, AutomergeRowCodec::new());
        conflict_stage(|| history::apply_sync_state_batch_for(&engine, self.0))
            .await
            .map_err(from_engine)?;
        let changes = engine.change_signal();
        Ok(Database {
            backend: DatabaseBackend::InMemory(engine),
            #[cfg(feature = "redb")]
            change_epoch: uuid::Uuid::nil(),
            changes,
        })
    }
}

impl HistorySession<'_> {
    /// Publishes a validated private stage and, for a compare, its durable receipt.
    /// # Errors
    /// Rejects stale or cancelled publications and non-pristine first uploads.
    pub async fn publish_stage<Q>(
        self,
        staged: &Database,
        publication: Option<history::HistoryPublication>,
        check: Q,
    ) -> Result<(), SyncError<Infallible>>
    where
        Q: FnOnce() -> Result<(), String> + MaybeSend,
    {
        #[allow(
            irrefutable_let_patterns,
            reason = "backend variants depend on features"
        )]
        let DatabaseBackend::InMemory(stage) = &staged.backend else {
            return Err(EngineError::Unsupported("expected private stage").into());
        };
        let origin = self.origin;
        macro_rules! publish {
            ($engine:expr) => {{
                let check = || ready(check());
                match publication {
                    Some(receipt) => {
                        history::compare_publish_history_for(
                            $engine,
                            stage,
                            MAX_REPLICA_BYTES,
                            receipt,
                            origin,
                            check,
                        )
                        .await
                    }
                    None => {
                        history::publish_initial_history_for(
                            $engine,
                            stage,
                            MAX_REPLICA_BYTES,
                            origin,
                            check,
                        )
                        .await
                    }
                }
            }};
        }
        match &self.database.backend {
            DatabaseBackend::InMemory(engine) => publish!(engine),
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => publish!(engine),
            #[cfg(feature = "redb")]
            DatabaseBackend::File(_) => {
                Err(EngineError::Unsupported("expected optimistic backend").into())
            }
        }
    }

    /// Reads a matching receipt or atomically cancels an uncommitted operation.
    /// # Errors
    /// Rejects mismatched tuples, unsupported backends and failed authorization.
    pub async fn resolve_local_publication<Q>(
        self,
        publication: history::HistoryPublication,
        check: Q,
    ) -> Result<bool, SyncError<Infallible>>
    where
        Q: FnOnce() -> Result<(), String> + MaybeSend,
    {
        let check = || ready(check());
        match &self.database.backend {
            DatabaseBackend::InMemory(engine) => {
                conflict_stage(|| {
                    history::resolve_history_publication_for(engine, publication, check)
                })
                .await
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                conflict_stage(|| {
                    history::resolve_history_publication_for(engine, publication, check)
                })
                .await
            }
            #[cfg(feature = "redb")]
            DatabaseBackend::File(_) => {
                Err(EngineError::Unsupported("expected optimistic backend").into())
            }
        }
    }

    /// Applies the exact private candidate if local history still matches `expected` and no
    /// replica tag exists when a new `tag` is supplied. An absent tag leaves metadata unchanged. This does not check the remote receipt;
    /// the caller must confirm that receipt and fence any running synchronization first.
    /// # Errors
    /// Returns an error for a changed history or tag, invalid stage, cancellation or failed commit.
    pub async fn publish_local<Q>(
        self,
        staged: &Database,
        expected: HistoryRevision,
        candidate: HistoryRevision,
        tag: impl Into<Option<Vec<u8>>>,
        check: Q,
    ) -> Result<(), SyncError<Infallible>>
    where
        Q: FnOnce() -> Result<(), String> + MaybeSend,
    {
        let tag = tag.into();
        let origin = self.origin;
        #[allow(
            clippy::manual_let_else,
            unreachable_patterns,
            irrefutable_let_patterns,
            reason = "pattern depends on enabled features"
        )]
        let DatabaseBackend::InMemory(stage) = &staged.backend else {
            return Err(EngineError::Unsupported(
                "local publication requires an in-memory candidate",
            )
            .into());
        };
        match &self.database.backend {
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                conflict_stage(|| {
                    history::publish_local_history_for(
                        engine,
                        stage,
                        MAX_REPLICA_BYTES,
                        expected,
                        candidate,
                        tag,
                        origin,
                        check,
                    )
                })
                .await
            }
            DatabaseBackend::InMemory(engine) => {
                conflict_stage(|| {
                    history::publish_local_history_for(
                        engine,
                        stage,
                        MAX_REPLICA_BYTES,
                        expected,
                        candidate,
                        tag,
                        origin,
                        check,
                    )
                })
                .await
            }
            #[cfg(feature = "redb")]
            DatabaseBackend::File(_) => Err(EngineError::Unsupported(
                "local publication requires an optimistic backend",
            )
            .into()),
        }
    }
}

/// Revisions of both sides of a delta pull, and the committed history they were read from.
pub struct DeltaRevisions {
    pub local: HistoryRevision,
    pub remote: HistoryRevision,
    pub(super) local_rows: Manifest,
}

/// Bounds history held in memory for one replica. Each sync session has its own, smaller budget.
pub(super) const MAX_REPLICA_BYTES: usize = 1 << 30;

/// Every row's canonical digest, read from persisted summaries.
pub(super) type Manifest = BTreeMap<SyncKey, history::StateDigest>;

pub(super) fn revision_of(manifest: &Manifest) -> HistoryRevision {
    history_revision_from_digests(manifest.iter().map(|(key, digest)| (key, *digest)))
}

impl Database {
    pub(super) async fn manifest(&self) -> Result<Manifest, EngineError> {
        let manifest = with_engine!(self, |engine| {
            conflict_stage(|| sync_manifest_for(engine)).await?
        });
        Ok(manifest.entries.into_iter().collect())
    }

    /// Returns the local revision, and the revision of the peer that sent `delta`.
    pub(crate) async fn delta_revisions(
        &self,
        delta: &RemoteDelta,
    ) -> Result<DeltaRevisions, Error> {
        let local_rows = self.manifest().await.map_err(from_engine)?;
        let local = revision_of(&local_rows);
        let mut manifest = local_rows.clone();
        manifest.retain(|key, _| !delta.absent.contains(key));
        manifest.extend(
            delta
                .units
                .values()
                .map(|unit| (unit.key.clone(), unit.digest)),
        );
        Ok(DeltaRevisions {
            local,
            remote: revision_of(&manifest),
            local_rows,
        })
    }

    /// Pulls the rows that differ from a peer that serves a pinned snapshot.
    pub(crate) async fn pull_delta<T>(
        &self,
        transport: &mut T,
        selection: Option<history::SyncSelection>,
        cursor: &mut history::RangeCursor,
        delta: &mut RemoteDelta,
    ) -> Result<(), SyncError<T::Error>>
    where
        T: SyncTransport + MaybeSend,
        T::Error: fmt::Display + MaybeSend,
    {
        let config = SessionConfig::default();
        match &self.backend {
            DatabaseBackend::InMemory(engine) => {
                conflict_stage(|| {
                    history::synchronize_pull_delta(
                        engine, transport, &config, selection, cursor, delta,
                    )
                })
                .await
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                conflict_stage(|| {
                    history::synchronize_pull_delta(
                        engine, transport, &config, selection, cursor, delta,
                    )
                })
                .await
            }
            #[cfg(feature = "redb")]
            DatabaseBackend::File(_) => {
                Err(EngineError::Unsupported("expected optimistic backend").into())
            }
        }
    }

    /// Reconciles a peer delta with only the local rows that it touches, plus the catalog
    /// and the migration ledger. Unchanged rows are neither read nor copied.
    pub(crate) async fn stage_delta(
        &self,
        delta: &RemoteDelta,
        records: &[HistoryRecord<'_>],
    ) -> Result<StagedHistory, Error> {
        conflict_stage(|| async {
            let records = record_policy(records)?;
            let mut shared = BTreeSet::new();
            let mut keys = delta.units.keys().cloned().collect::<BTreeSet<_>>();
            keys.extend(delta.absent.iter().cloned());
            for key in self.manifest().await?.into_keys() {
                let SyncKey::Row { table, .. } = &key;
                if catalog_table_for_storage(table).is_some() || table == MIGRATIONS {
                    if !delta.units.contains_key(&key) && !delta.absent.contains(&key) {
                        shared.insert(key.clone());
                    }
                    keys.insert(key);
                }
            }
            let left = with_engine!(self, |engine| {
                conflict_stage(|| {
                    export_sync_state_keys_for(
                        engine,
                        keys.into_iter().collect(),
                        MAX_REPLICA_BYTES,
                    )
                })
                .await?
            });
            let mut right = left
                .iter()
                .filter(|unit| shared.contains(&unit.key))
                .cloned()
                .chain(delta.units.values().cloned())
                .collect::<Vec<_>>();
            right.sort_unstable_by(|left, right| left.key.cmp(&right.key));
            reconcile(left, right, &records).await
        })
        .await
        .map_err(from_engine)
    }

    /// A view of this database with `staged` applied in memory. Nothing is copied or written.
    pub(crate) async fn candidate(&self, staged: StagedHistory) -> Result<Self, Error> {
        #[allow(
            irrefutable_let_patterns,
            reason = "backend variants depend on features"
        )]
        let kernel = match &self.backend {
            DatabaseBackend::InMemory(engine) => InMemoryKernel::over(engine.kernel().clone()),
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => InMemoryKernel::over(engine.kernel().clone()),
            #[cfg(feature = "redb")]
            DatabaseBackend::File(_) => {
                return Err(from_engine(EngineError::Unsupported(
                    "expected optimistic backend",
                )));
            }
        };
        let mut expected = self.manifest().await.map_err(from_engine)?;
        expected.extend(staged.0.iter().map(|unit| (unit.key.clone(), unit.digest)));
        let view = staged.apply(kernel).await?;
        // A merge that resolves a duplicate identity rewrites a row outside the stage.
        if view.history_revision().await? != revision_of(&expected) {
            return Err(from_engine(EngineError::InvalidQuery(
                "History record identity collision",
            )));
        }
        Ok(view)
    }

    /// Captures bounded history in one transaction, independent of later source writes.
    ///
    /// # Errors
    /// Returns an error if the snapshot fails or exceeds the session budget.
    pub async fn pin_history(&self) -> Result<StagedHistory, Error> {
        self.staging_snapshot()
            .await
            .map(StagedHistory)
            .map_err(from_engine)
    }

    /// Reads the exact bounded history revision from one transaction using persisted summaries.
    /// # Errors
    /// Returns an error if the summary read fails.
    pub async fn history_revision(&self) -> Result<HistoryRevision, Error> {
        match &self.backend {
            DatabaseBackend::InMemory(engine) => {
                conflict_stage(|| history::history_revision_for(engine))
                    .await
                    .map_err(from_engine)
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                conflict_stage(|| history::history_revision_for(engine))
                    .await
                    .map_err(from_engine)
            }
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => {
                let engine = resource
                    .read()
                    .await
                    .map_err(EngineError::custom)
                    .map_err(from_engine)?;
                conflict_stage(|| history::history_revision_for(&*engine))
                    .await
                    .map_err(from_engine)
            }
        }
    }

    /// Captures each database separately and reconciles the snapshots in private memory.
    /// Neither source is written, including on failure. Both must have exactly the listed active
    /// tables with matching schemas, after any migration fast-forward. Each snapshot and the result have the default history session
    /// payload limit. This limit does not bound decoded memory.
    ///
    /// The runner's `_ofdb_migrations` rows must have identical history or be unedited,
    /// independently applied copies of the same versions, descriptions and fingerprints.
    /// One ledger can be a prefix of the other. The older side then takes the newer catalog.
    /// The stage marks redundant copies deleted without removing their history. Previously staged
    /// redundant tombstones are accepted only with the same canonical live copy. The caller must
    /// still verify the ledger against its expected migration plan.
    ///
    /// This checks retained application IDs and the provenance of visible encrypted field tuples,
    /// not ciphertext authenticity, remote authorization, or source freshness.
    /// It cannot approve publication. A publisher must still compare against both sources under
    /// their write fences. Only use this with databases obtained through trusted or authorized paths.
    ///
    /// # Errors
    ///
    /// Rejects invalid policy, incompatible schemas or migration history, unverifiable identities,
    /// lost rows or tombstones, and live protected tuples that were not present in either live source.
    /// Split envelopes with conflicts require an explicit resolution policy and a unique,
    /// complete source for the canonical value. Resolution retains both sources' native changes.
    pub async fn stage_history(
        &self,
        other: &Self,
        records: &[HistoryRecord<'_>],
    ) -> Result<StagedHistory, Error> {
        conflict_stage(|| async {
            let records = record_policy(records)?;
            let left = self.staging_snapshot().await?;
            let right = other.staging_snapshot().await?;
            reconcile(left, right, &records).await
        })
        .await
        .map_err(from_engine)
    }

    async fn staging_snapshot(&self) -> Result<Vec<SyncStateUnit>, EngineError> {
        match &self.backend {
            DatabaseBackend::InMemory(engine) => {
                conflict_stage(|| export_sync_state_bounded_for(engine, MAX_REPLICA_BYTES)).await
            }
            #[cfg(all(feature = "indexeddb", target_arch = "wasm32", target_os = "unknown"))]
            DatabaseBackend::IndexedDb(engine) => {
                conflict_stage(|| export_sync_state_bounded_for(engine, MAX_REPLICA_BYTES)).await
            }
            #[cfg(feature = "redb")]
            DatabaseBackend::File(resource) => {
                let engine = resource.read().await.map_err(EngineError::custom)?;
                conflict_stage(|| export_sync_state_bounded_for(&*engine, MAX_REPLICA_BYTES)).await
            }
        }
    }
}

type Policy<'a> = BTreeMap<&'a str, HistoryRecord<'a>>;
type Stage = Engine<InMemoryKernel, AutomergeRowCodec>;
type Claims = BTreeMap<SyncKey, Claim>;

struct Claim {
    identity: Value,
    stable: Vec<Value>,
    envelope: Option<Vec<Value>>,
    envelope_conflicted: bool,
}

fn record_policy<'a>(records: &[HistoryRecord<'a>]) -> Result<Policy<'a>, EngineError> {
    let mut policy = BTreeMap::new();
    for record in records {
        let columns = record.envelope.iter().copied().collect::<BTreeSet<_>>();
        let stable = record.stable.iter().copied().collect::<BTreeSet<_>>();
        let resolve_by = record.resolve_by.iter().copied().collect::<BTreeSet<_>>();
        if record.table.is_empty()
            || catalog_table_for_storage(record.table).is_some()
            || record.identity.is_empty()
            || columns.is_empty()
            || columns.contains("")
            || columns.contains(record.identity)
            || columns.len() != record.envelope.len()
            || (!resolve_by.is_empty()
                && (resolve_by.len() < 2
                    || resolve_by.len() != record.resolve_by.len()
                    || !resolve_by.is_subset(&columns)
                    || !columns.is_disjoint(&stable)))
            || stable.len() != record.stable.len()
            || stable.contains("")
            || stable.contains(record.identity)
            || policy.insert(record.table, *record).is_some()
        {
            return Err(EngineError::InvalidQuery("Invalid history record policy"));
        }
    }
    if policy.is_empty() {
        return Err(EngineError::InvalidQuery("History record policy is empty"));
    }
    Ok(policy)
}

async fn reconcile(
    left: Vec<SyncStateUnit>,
    right: Vec<SyncStateUnit>,
    policy: &Policy<'_>,
) -> Result<StagedHistory, EngineError> {
    let left: Arc<[SyncStateUnit]> = left.into();
    let right: Arc<[SyncStateUnit]> = right.into();
    let left_keys = history_keys(&left);
    let right_keys = history_keys(&right);
    let stage = Engine::new(InMemoryKernel::new(), AutomergeRowCodec::new());
    let other = Engine::new(InMemoryKernel::new(), AutomergeRowCodec::new());
    conflict_stage(|| history::apply_sync_state_batch_for(&stage, left.to_vec())).await?;
    conflict_stage(|| history::apply_sync_state_batch_for(&other, right.to_vec())).await?;
    let ledgers = migration_ledgers(&left, &right, &stage, &other).await?;
    if let Some(ledgers) = &ledgers {
        fast_forward(ledgers, (&left, &stage), (&right, &other)).await?;
    }
    let (schemas, left_claims) =
        conflict_stage(|| observe(&stage, policy, &left_keys, Some(&left))).await?;
    let (right_schemas, right_claims) =
        conflict_stage(|| observe(&other, policy, &right_keys, Some(&right))).await?;
    require_same_schema(&schemas, &right_schemas)?;
    verify_source_groups(&left, &left_claims, policy)?;
    verify_source_groups(&right, &right_claims, policy)?;
    let mut redundant = ledgers.map_or_else(|| Ok(Vec::new()), redundant_migrations)?;
    drop(other);

    conflict_stage(|| history::apply_sync_state_batch_for(&stage, right.to_vec())).await?;
    let keys = left_keys.union(&right_keys).cloned().collect();
    let (merged_schemas, merged) = conflict_stage(|| observe(&stage, policy, &keys, None)).await?;
    require_same_schema(&schemas, &merged_schemas)?;
    let mut resolutions = Vec::new();
    for (key, claim) in &merged {
        let SyncKey::Row { table, .. } = key;
        let record = &policy[table.as_str()];
        if let Some(values) =
            verify_claim(record, claim, left_claims.get(key), right_claims.get(key))?
        {
            let assignments = record
                .envelope
                .iter()
                .map(|name| (*name).to_owned())
                .zip(values.iter().cloned())
                .collect();
            resolutions.push((key.clone(), assignments));
        }
    }
    resolve_groups(&stage, resolutions).await?;
    redundant.retain(|row| {
        merged
            .get(&SyncKey::Row {
                table: MIGRATIONS.into(),
                row: *row,
            })
            .is_some_and(|claim| claim.envelope.is_some())
    });
    if !redundant.is_empty() {
        suppress_migrations(&stage, redundant).await?;
    }
    let units = conflict_stage(|| export_sync_state_bounded_for(&stage, MAX_REPLICA_BYTES)).await?;
    if history_keys(&units) != keys {
        return Err(EngineError::InvalidQuery(
            "Stage did not retain all history keys",
        ));
    }
    Ok(StagedHistory(units))
}

pub(super) const MIGRATIONS: &str = "_ofdb_migrations";
const INCOMPATIBLE_MIGRATIONS: EngineError =
    EngineError::InvalidQuery("Incompatible migration history");

fn migration_units(units: &[SyncStateUnit]) -> impl Iterator<Item = &SyncStateUnit> + Clone {
    units.iter().filter(|unit| {
        let SyncKey::Row { table, .. } = &unit.key;
        table == MIGRATIONS
    })
}

type Ledgers<'a> = (MigrationDefinitions<'a>, MigrationDefinitions<'a>);

/// Decodes both ledgers when they differ. Shared versions must have one definition, and the
/// shorter ledger must be an exact prefix of the longer one.
async fn migration_ledgers<'a>(
    left: &'a [SyncStateUnit],
    right: &'a [SyncStateUnit],
    stage: &Stage,
    other: &Stage,
) -> Result<Option<Ledgers<'a>>, EngineError> {
    let left = migration_units(left);
    let right = migration_units(right);
    if left.clone().eq(right.clone()) {
        return Ok(None);
    }
    let left = migration_definitions(stage, left).await?;
    let right = migration_definitions(other, right).await?;
    if left.is_empty()
        || right.is_empty()
        || left
            .iter()
            .zip(&right)
            .any(|((version, left), (other, right))| version != other || left.0 != right.0)
    {
        return Err(INCOMPATIBLE_MIGRATIONS);
    }
    Ok(Some((left, right)))
}

/// Gives the replica with the shorter ledger the catalog of the longer one, so both sources
/// are observed with the superset schema.
async fn fast_forward(
    (left, right): &Ledgers<'_>,
    (left_units, stage): (&[SyncStateUnit], &Stage),
    (right_units, other): (&[SyncStateUnit], &Stage),
) -> Result<(), EngineError> {
    let (units, older) = match left.len().cmp(&right.len()) {
        Ordering::Less => (right_units, stage),
        Ordering::Greater => (left_units, other),
        Ordering::Equal => return Ok(()),
    };
    let catalog = units
        .iter()
        .filter(|unit| {
            let SyncKey::Row { table, .. } = &unit.key;
            catalog_table_for_storage(table).is_some()
        })
        .cloned()
        .collect();
    conflict_stage(|| history::apply_sync_state_batch_for(older, catalog)).await
}

fn redundant_migrations((left, right): Ledgers<'_>) -> Result<Vec<Uuid>, EngineError> {
    let mut redundant = Vec::new();
    for (version, (definition, first, left_rows)) in left {
        let Some((other_definition, second, right_rows)) = right.get(&version) else {
            continue;
        };
        if &definition != other_definition
            || left_rows.iter().any(|(key, (unit, left_row))| {
                right_rows.get(key).is_some_and(|(other, right_row)| {
                    if unit.state.is_empty() == other.state.is_empty() {
                        unit.digest != other.digest
                    } else {
                        left_row != right_row
                    }
                })
            })
        {
            return Err(INCOMPATIBLE_MIGRATIONS);
        }
        if first.key != second.key {
            let SyncKey::Row { row, .. } = (&first.key).max(&second.key);
            redundant.push(*row);
        }
    }
    Ok(redundant)
}

type MigrationRows<'a> = BTreeMap<SyncKey, (&'a SyncStateUnit, value::Row)>;
type MigrationDefinitions<'a> =
    BTreeMap<u32, ((String, Vec<u8>), &'a SyncStateUnit, MigrationRows<'a>)>;

async fn migration_definitions<'a>(
    stage: &Stage,
    units: impl Iterator<Item = &'a SyncStateUnit>,
) -> Result<MigrationDefinitions<'a>, EngineError> {
    let units = units
        .map(|unit| {
            let SyncKey::Row { row, .. } = &unit.key;
            (*row, unit)
        })
        .collect::<BTreeMap<_, _>>();
    let view = stage
        .read_transaction(|codec, tx| {
            Box::pin(
                async move { conflict_stage(|| codec.observe_table_state(tx, MIGRATIONS)).await },
            )
        })
        .await?;
    if view.columns
        != [
            "id",
            "version",
            "description",
            "fingerprint",
            "execution_time",
        ]
        || units.len() != view.rows.len()
    {
        return Err(INCOMPATIBLE_MIGRATIONS);
    }
    let mut definitions = BTreeMap::new();
    for row in view.rows {
        let unit = *units.get(&row.id).ok_or(INCOMPATIBLE_MIGRATIONS)?;
        let [
            Value::Uuid(_),
            Value::Integer(version),
            Value::Text(description),
            Value::Blob(fingerprint),
            Value::Integer(elapsed),
        ] = row.row.values.as_slice()
        else {
            return Err(INCOMPATIBLE_MIGRATIONS);
        };
        let version = u32::try_from(*version).map_err(|_error| INCOMPATIBLE_MIGRATIONS)?;
        let unedited = if row.deleted && unit.state.is_empty() {
            AutomergeRowCodec::tombstone_is_unedited_insert(&unit.metadata)?
        } else {
            AutomergeRowCodec::is_unedited_insert(&unit.state, &view.columns)?
        };
        if !row.conflicts.is_empty()
            || (!row.deleted && !unit.metadata.is_empty())
            || !unedited
            || version == 0
            || fingerprint.len() != 32
            || *elapsed < 0
        {
            return Err(INCOMPATIBLE_MIGRATIONS);
        }
        let definition = (description.clone(), fingerprint.clone());
        let (existing, live, rows) = definitions
            .entry(version)
            .or_insert_with(|| (definition.clone(), None, MigrationRows::new()));
        if *existing != definition || (!row.deleted && live.replace(unit).is_some()) {
            return Err(INCOMPATIBLE_MIGRATIONS);
        }
        rows.insert(unit.key.clone(), (unit, row.row));
    }
    // A previous stage can leave redundant untouched inserts as tombstones. The same
    // canonical minimum must still be the sole live copy on that side.
    definitions
        .into_iter()
        .map(|(version, (definition, live, rows))| {
            let live = live.ok_or(INCOMPATIBLE_MIGRATIONS)?;
            if rows.first_key_value().map(|(key, _)| key) != Some(&live.key) {
                return Err(INCOMPATIBLE_MIGRATIONS);
            }
            Ok((version, (definition, live, rows)))
        })
        .collect()
}

async fn suppress_migrations(stage: &Stage, redundant: Vec<Uuid>) -> Result<(), EngineError> {
    let tables = [MIGRATIONS.to_string()];
    conflict_stage(|| {
        stage.mutate_tables(&tables, |codec, tx| {
            Box::pin(async move {
                let mut mutations = MutationSummary::default();
                for row in redundant {
                    let (old, new) = codec.delete_row(tx, MIGRATIONS, &row).await?;
                    if old.is_none() {
                        return Err(INCOMPATIBLE_MIGRATIONS);
                    }
                    mutations.record_row(RowMutation {
                        table: MIGRATIONS.into(),
                        row,
                        old,
                        new,
                    });
                }
                Ok(((), mutations))
            })
        })
    })
    .await
}

fn history_keys(units: &[SyncStateUnit]) -> BTreeSet<SyncKey> {
    units.iter().map(|unit| unit.key.clone()).collect()
}

type Layout = (Vec<TableSchema>, Vec<IndexSchema>);

fn require_same_schema(left: &Layout, right: &Layout) -> Result<(), EngineError> {
    if left != right {
        return Err(EngineError::InvalidQuery(
            "Incompatible history table schemas",
        ));
    }
    Ok(())
}

async fn observe(
    stage: &Stage,
    policy: &Policy<'_>,
    keys: &BTreeSet<SyncKey>,
    source: Option<&Arc<[SyncStateUnit]>>,
) -> Result<(Layout, Claims), EngineError> {
    if !conflict_stage(|| stage.table_names())
        .await?
        .iter()
        .map(String::as_str)
        .eq(policy.keys().copied())
    {
        return Err(EngineError::InvalidQuery(
            "History tables do not match record policy",
        ));
    }
    let names = policy.keys().copied().collect::<Vec<_>>();
    let (schemas, indices, _) = conflict_stage(|| stage.observe_schema(&names, None)).await?;
    let mut claims = Claims::new();
    for (record, schema) in policy.values().zip(&schemas) {
        if !schema
            .columns
            .iter()
            .filter(|column| column.primary_key)
            .map(|column| column.name.as_str())
            .eq([record.identity])
        {
            return Err(EngineError::InvalidQuery(
                "History identity is not the sole primary key",
            ));
        }
        let table = schema.name.clone();
        let source = source.cloned();
        let columns = schema
            .columns
            .iter()
            .map(|column| {
                (
                    column.name.clone(),
                    column.r#type,
                    column.default.clone(),
                    column.name == record.identity || record.stable.contains(&column.name.as_str()),
                )
            })
            .collect::<Vec<_>>();
        let view = stage
            .read_transaction(|codec, tx| {
                Box::pin(async move {
                    if let Some(units) = source {
                        for unit in units.iter() {
                            let SyncKey::Row { table: name, row } = &unit.key;
                            if name == &table {
                                let payloads = [unit.state.as_slice()];
                                conflict_stage(|| {
                                    codec.inspect_history(
                                        tx,
                                        &table,
                                        *row,
                                        &payloads,
                                        &unit.metadata,
                                        &columns,
                                    )
                                })
                                .await
                                .map_err(|_error| {
                                    EngineError::InvalidQuery("Unverifiable stable record history")
                                })?;
                            }
                        }
                    }
                    conflict_stage(|| codec.observe_table_state(tx, &table)).await
                })
            })
            .await?;
        collect_claims(record, view, &mut claims)?;
    }
    if !keys
        .iter()
        .filter(|key| {
            let SyncKey::Row { table, .. } = key;
            catalog_table_for_storage(table).is_none()
        })
        .eq(claims.keys())
    {
        return Err(EngineError::InvalidQuery(
            "History row has no verifiable record state",
        ));
    }
    Ok(((schemas, indices), claims))
}

fn collect_claims(
    record: &HistoryRecord<'_>,
    view: TableStateView,
    claims: &mut Claims,
) -> Result<(), EngineError> {
    let position = |name| {
        view.columns
            .iter()
            .position(|column| column == name)
            .ok_or(EngineError::InvalidQuery("History record column is absent"))
    };
    let identity = position(record.identity)?;
    let stable = record
        .stable
        .iter()
        .map(|name| position(*name))
        .collect::<Result<Vec<_>, _>>()?;
    let envelope = record
        .envelope
        .iter()
        .map(|name| position(*name))
        .collect::<Result<Vec<_>, _>>()?;
    let mut seen = BTreeSet::new();
    for row in view.rows {
        let id = row.row.values[identity].clone();
        let stable = stable
            .iter()
            .map(|index| row.row.values[*index].clone())
            .collect::<Vec<_>>();
        if id == Value::Null
            || stable.contains(&Value::Null)
            || row.conflicts.iter().any(|(column, _)| {
                column == record.identity || record.stable.contains(&column.as_str())
            })
        {
            return Err(EngineError::InvalidQuery(
                "Unverifiable history record identity",
            ));
        }
        if !seen.insert(id.clone()) {
            return Err(EngineError::InvalidQuery(
                "History record identity collision",
            ));
        }
        let envelope_conflicted = !row.deleted
            && envelope.len() > 1
            && row
                .conflicts
                .iter()
                .any(|(column, _)| record.envelope.contains(&column.as_str()));
        let envelope = (!row.deleted).then(|| {
            envelope
                .iter()
                .map(|index| row.row.values[*index].clone())
                .collect()
        });
        claims.insert(
            SyncKey::Row {
                table: view.name.clone(),
                row: row.id,
            },
            Claim {
                identity: id,
                stable,
                envelope,
                envelope_conflicted,
            },
        );
    }
    Ok(())
}

const SPLIT_CONFLICT: EngineError =
    EngineError::InvalidQuery("Incompatible split history envelope: column conflict");

fn verify_source_groups(
    units: &[SyncStateUnit],
    claims: &Claims,
    policy: &Policy<'_>,
) -> Result<(), EngineError> {
    for unit in units {
        let Some(claim) = claims.get(&unit.key) else {
            continue;
        };
        if claim.envelope_conflicted {
            return Err(SPLIT_CONFLICT);
        }
        let SyncKey::Row { table, .. } = &unit.key;
        let record = &policy[table.as_str()];
        if let Some(values) = &claim.envelope
            && !record.resolve_by.is_empty()
        {
            if values.contains(&Value::Null) {
                return Err(EngineError::InvalidQuery(
                    "Incomplete source history envelope",
                ));
            }
            AutomergeRowCodec::verify_history_group(&unit.state, record.resolve_by)?;
        }
    }
    Ok(())
}

async fn resolve_groups(
    stage: &Stage,
    resolutions: Vec<(SyncKey, Vec<(String, Value)>)>,
) -> Result<(), EngineError> {
    if resolutions.is_empty() {
        return Ok(());
    }
    let units = stage
        .read_transaction(|codec, tx| {
            Box::pin(async move {
                let mut units = Vec::with_capacity(resolutions.len());
                for (key, assignments) in resolutions {
                    let SyncKey::Row { table, row } = &key;
                    let snapshot = codec
                        .resolve_history_group(tx, table, row, &assignments)
                        .await?;
                    let metadata = codec.export_metadata(tx, table, *row).await?;
                    units.push(SyncStateUnit::from_codec(codec, key, snapshot, metadata)?);
                }
                Ok(units)
            })
        })
        .await?;
    conflict_stage(|| history::apply_sync_state_batch_for(stage, units)).await
}

fn verify_claim<'a>(
    record: &HistoryRecord<'_>,
    merged: &Claim,
    left: Option<&'a Claim>,
    right: Option<&'a Claim>,
) -> Result<Option<&'a [Value]>, EngineError> {
    let sources = [left, right];
    if sources
        .into_iter()
        .flatten()
        .any(|source| source.identity != merged.identity || source.stable != merged.stable)
    {
        return Err(EngineError::InvalidQuery(
            "Logical Row changed history record identity",
        ));
    }
    let deleted = sources
        .into_iter()
        .flatten()
        .any(|source| source.envelope.is_none());
    if deleted != merged.envelope.is_none() {
        return Err(EngineError::InvalidQuery(
            "History record deletion did not match source tombstones",
        ));
    }
    if merged.envelope_conflicted {
        let Some(selector) = record.resolve_by.first() else {
            return Err(SPLIT_CONFLICT);
        };
        let index = record
            .envelope
            .iter()
            .position(|column| column == selector)
            .expect("record policy validates the selector column");
        let canonical = &merged
            .envelope
            .as_ref()
            .expect("live conflict has an envelope")[index];
        let mut matches = sources.into_iter().flatten().filter_map(|source| {
            source
                .envelope
                .as_deref()
                .filter(|values| &values[index] == canonical)
        });
        if let (Some(winner), None) = (matches.next(), matches.next()) {
            return Ok(Some(winner));
        }
        return Err(EngineError::InvalidQuery(
            "Ambiguous canonical source history envelope",
        ));
    }
    if !sources
        .into_iter()
        .flatten()
        .any(|source| source.envelope == merged.envelope)
    {
        return Err(EngineError::InvalidQuery(
            "History envelope did not come from one source row",
        ));
    }
    Ok(None)
}

#[cfg(all(test, feature = "in-memory", feature = "sql"))]
mod tests {
    use core::{convert::Infallible, future::ready};

    use history::{HistoryPublication, SyncError};

    use super::{Database, DatabaseBackend};

    async fn execute(database: &Database, sql: &str) {
        database
            .client()
            .execute_sql(sql, None)
            .await
            .expect("execute fixture SQL");
    }

    #[tokio::test]
    async fn publication_budget_covers_only_the_mutated_rows() {
        let destination = Database::in_memory();
        execute(
            &destination,
            "CREATE TABLE items (id TEXT PRIMARY KEY, body TEXT)",
        )
        .await;
        for id in 0..32 {
            let body = (0..128)
                .map(|_| uuid::Uuid::new_v4().simple().to_string())
                .collect::<String>();
            execute(
                &destination,
                &format!("INSERT INTO items VALUES ('{id}', '{body}')"),
            )
            .await;
        }
        let staged = destination
            .pin_history()
            .await
            .expect("pin history")
            .into_memory_database()
            .await
            .expect("materialize candidate");
        execute(&staged, "UPDATE items SET body = 'edited' WHERE id = '7'").await;
        let publication = HistoryPublication {
            operation: uuid::Uuid::now_v7(),
            expected: destination.history_revision().await.expect("expected"),
            candidate: staged.history_revision().await.expect("candidate"),
        };
        #[allow(
            irrefutable_let_patterns,
            reason = "backend variants depend on features"
        )]
        let (DatabaseBackend::InMemory(engine), DatabaseBackend::InMemory(stage)) =
            (&destination.backend, &staged.backend)
        else {
            unreachable!("both databases are in memory");
        };
        history::compare_publish_history_for(
            engine,
            stage,
            32 * 1024,
            publication,
            engine::CommitOrigin::RemoteSync,
            || ready(Ok(())),
        )
        .await
        .map_err(|error: SyncError<Infallible>| error)
        .expect("publish a delta much smaller than the database");
        assert_eq!(
            destination.history_revision().await.expect("result"),
            publication.candidate
        );
    }

    #[tokio::test]
    async fn a_candidate_cannot_change_a_row_outside_the_stage() {
        let schema = "CREATE TABLE items (id TEXT PRIMARY KEY, body TEXT)";
        let local = Database::in_memory();
        let other = Database::in_memory();
        for (database, body) in [(&local, "kept"), (&other, "impostor")] {
            execute(database, schema).await;
            execute(
                database,
                &format!("INSERT INTO items VALUES ('a', '{body}')"),
            )
            .await;
        }
        let impostor = other
            .export_history()
            .await
            .expect("export")
            .into_iter()
            .filter(|unit| {
                let history::SyncKey::Row { table, .. } = &unit.key;
                table == "items"
            })
            .collect();

        local
            .candidate(super::StagedHistory(impostor))
            .await
            .expect_err("the merge would change the row that holds this identity");
    }

    #[tokio::test]
    async fn publication_receipts_keep_a_bounded_window_of_the_newest_operations() {
        let database = Database::in_memory();
        let revision = database.history_revision().await.expect("revision");
        let publication = || HistoryPublication {
            operation: uuid::Uuid::now_v7(),
            expected: revision,
            candidate: revision,
        };
        let resolve = async |publication| {
            database
                .history_session()
                .resolve_local_publication(publication, || Ok(()))
                .await
        };
        let oldest = publication();
        resolve(oldest).await.expect("cancel the oldest operation");
        let kept = publication();
        resolve(kept).await.expect("cancel a newer operation");
        for _ in 1..history::MAX_PUBLICATION_RECEIPTS {
            resolve(publication()).await.expect("cancel an operation");
        }
        // A retained operation rejects reuse with another tuple. An evicted one is unknown.
        let reuse = |publication: HistoryPublication| HistoryPublication {
            candidate: [1; 32],
            ..publication
        };
        resolve(reuse(kept)).await.expect_err("retained operation");
        assert!(!resolve(reuse(oldest)).await.expect("oldest was evicted"));
    }
}
