# 05. Unify delta-staged validation, schema upgrades, and non-blocking publication

Status: ready-for-agent

Work status: resolved

Blocked by: #02, #03, #04

Spec: [Reliable, bounded, delta-first SQL synchronization](../spec.md)

## What to build

Unify initial attach, reload, steady-state browser sync, direct peer sync, and scoped table sync on incremental delta-staged validation and guarded delta publication. Let the caller migrate a private copy of an older peer, remove per-frame IndexedDB `PublicationFence` aborts during concurrent user edits, and bound publication receipt storage.

## Acceptance checks

- [x] Remove the unvalidated `established` live-exchange bypass in `reconcile_replica`. Enforce `HistoryRecord` primary-key uniqueness, `stable` column immutability, atomic encrypted `envelope` co-write provenance, deterministic `resolve_by` split-envelope resolution, and caller candidate validation incrementally on touched tables and candidate Logical Rows on every sync round (initial, reload, steady-state, and `directReplica`) without cloning or transferring unchanged rows.
- [x] Fix `TableScope` and `inspect_history` to validate incoming multi-change and chained row deltas cumulatively in dependency order against base + prior staged changes in the batch, and construct `SyncCandidateView` only for touched tables/rows (removing upfront full-DB exports and $O(M \cdot N)$ per-row full-table re-observations).
- [x] Support schema upgrades without sync code for `_ofdb_migrations`: when the schema of a peer differs, the caller runs its migrations on a private copy of that history before reconciliation. Schemas that still differ are rejected. Replaced the earlier ledger fast-forward; see [SQL migrations ticket 04](../../sql-migrations/issues/04-delete-migration-code-from-sync.md).
- [x] Replace whole-database `ComparePublish` and `publish_local` exports/scans with guarded delta publication: verify base and resulting `HistoryRevision`s from persisted row summaries without loading unchanged Automerge documents, and merge and re-index only mutated rows.
- [x] Remove per-frame IndexedDB `PublicationFence` transactions during browser publication. Export outbound deltas from one pinned local snapshot so continuous local user writes during an in-flight `ComparePublish` never abort the upload or livelock sync; converge both the remote publication and concurrent local edits cleanly. Prune `ofdb:local:publish-receipts` under bounded capacity/TTL retention.

## Scope and evidence

`db/sql-history`, `db/sql`, `db/sql-wasm`, and `packages/sql` own these changes. Do not retain whole-database fallback paths or unbounded receipt tables. Current `reconcile_replica` bypasses `HistoryRecord` and `validate` whenever `established` is set (allowing split encrypted envelopes in live storage), `stage_history` rejects unequal `_ofdb_migrations` sets (`!left.keys().eq(right.keys())`), `inspect_history` fails on multi-change deltas, `ComparePublish` reconstructs the entire Database ~25 times per 1-row browser edit, and `PublicationFence` runs an IndexedDB transaction per WebSocket frame and aborts uploads on any concurrent user write. Production Storage and SDK adapter checkpoints are covered in ticket 06.

## Comments

### Delivered

- Browser replicas stage and validate on every round. The `established` live exchange and the `sync` intent are removed.
- Scoped sessions no longer export the whole database first. The candidate view holds only touched tables.
- Publication compares persisted summaries and loads, merges and re-indexes only changed rows.
- Receipts keep the 1024 newest operation IDs. There is no TTL.

- A round pulls only differing rows and stages them in an overlay over the local database. A first upload and a pristine restore run the record policy and the validator.
- Changes are inspected cumulatively per row, in dependency order.
- The browser publishes the catalog and only the rows that differ.

### Limits

- The catalog rows enter every stage and publication, changed or not.
- A round with a different peer schema copies both histories into memory.
- A direct peer that still has the older schema refuses an upgraded publication until its application runs its migrations.
- After a pristine restore of an older copy, the next round uploads the upgrade. The restore does not schedule it.
- A first upload and a pristine restore hold the full history in memory, bounded by the 1 GiB replica limit. Every row is new to one side.
- A browser restore holds the pulled delta in memory until it publishes.
- The cost of a browser round grows with the total row count, not only with the changed rows.
- A direct peer takes an upload in one session, so an interrupted upload starts again.
- The validator receives the whole overlay view. It is not told which rows changed. A round with equal revisions stages nothing and does not call it.
- The tests above one session budget in `replica_delta.rs` are ignored capacity tests.
- Direct replica pull reads one snapshot per discovery page. A concurrent write on the serving side can fail the round.
- No test covers the delta byte limit of a pull.
- A local edit during publication is rebased at most 4 times, then left for the next round.
