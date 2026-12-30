# 05. Unify delta-staged validation, rolling migrations, and non-blocking publication

Status: ready-for-agent

Work status: resolved

Blocked by: #02, #03, #04

Spec: [Reliable, bounded, delta-first SQL synchronization](../spec.md)

## What to build

Unify initial attach, reload, steady-state browser sync, direct peer sync, and scoped table sync on incremental delta-staged validation and guarded delta publication. Support rolling forward schema migrations across peers, remove per-frame IndexedDB `PublicationFence` aborts during concurrent user edits, and bound publication receipt storage.

## Acceptance checks

- [ ] Remove the unvalidated `established` live-exchange bypass in `reconcile_replica`. Enforce `HistoryRecord` primary-key uniqueness, `stable` column immutability, atomic encrypted `envelope` co-write provenance, deterministic `resolve_by` split-envelope resolution, and caller candidate validation incrementally on touched tables and candidate Logical Rows on every sync round (initial, reload, steady-state, and `directReplica`) without cloning or transferring unchanged rows.
- [ ] Fix `TableScope` and `inspect_history` to validate incoming multi-change and chained row deltas cumulatively in dependency order against base + prior staged changes in the batch, and construct `SyncCandidateView` only for touched tables/rows (removing upfront full-DB exports and $O(M \cdot N)$ per-row full-table re-observations).
- [x] Support rolling schema upgrades in staged reconciliation: when one Replica's `_ofdb_migrations` ledger (version, description, fingerprint) is an exact prefix subset of the peer's and catalog DDL extends cleanly to the superset schema, fast-forward the older Replica's catalog and deduplicate untouched migration ledger inserts; reject only divergent or conflicting same-version migrations.
- [ ] Replace whole-database `ComparePublish` and `publish_local` exports/scans with guarded delta publication: verify base and resulting `HistoryRevision`s from persisted row summaries without loading unchanged Automerge documents, and merge and re-index only mutated rows.
- [x] Remove per-frame IndexedDB `PublicationFence` transactions during browser publication. Export outbound deltas from one pinned local snapshot so continuous local user writes during an in-flight `ComparePublish` never abort the upload or livelock sync; converge both the remote publication and concurrent local edits cleanly. Prune `ofdb:local:publish-receipts` under bounded capacity/TTL retention.

## Scope and evidence

`db/sql-history`, `db/sql`, `db/sql-wasm`, and `packages/sql` own these changes. Do not retain whole-database fallback paths or unbounded receipt tables. Current `reconcile_replica` bypasses `HistoryRecord` and `validate` whenever `established` is set (allowing split encrypted envelopes in live storage), `stage_history` rejects unequal `_ofdb_migrations` sets (`!left.keys().eq(right.keys())`), `inspect_history` fails on multi-change deltas, `ComparePublish` reconstructs the entire Database ~25 times per 1-row browser edit, and `PublicationFence` runs an IndexedDB transaction per WebSocket frame and aborts uploads on any concurrent user write. Production Storage and SDK adapter checkpoints are covered in ticket 06.

## Comments

### Delivered

- Browser replicas stage and validate on every round. The `established` live exchange and the `sync` intent are removed.
- Scoped sessions no longer export the whole database first. The candidate view holds only touched tables.
- Publication compares persisted summaries and loads, merges and re-indexes only changed rows.
- Receipts keep the 1024 newest operation IDs. There is no TTL.

### Not met (unchecked above)

- Check 1: each browser round still pulls and clones the whole remote database, and `stage_history` exports both sides in full. The 64 MiB session limit now applies to established replicas. `receive_replica` runs the caller validator, not the `HistoryRecord` checks. A delta-staged overlay needs a pull that transfers only differing rows with both source states.
- Check 2: each change is still inspected against the committed base, not against earlier changes in the batch. Chained changes to one row are accepted (`db/sql/tests/scoped_exchange.rs`); no failing case was found.
- Check 4: the commit side is done. The browser still uploads the full candidate in `ComparePublish` and pins its full local history.
- Check 5 note: a local edit during publication is rebased at most 4 times, then left for the next round.
