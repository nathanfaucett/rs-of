# 05. Unify delta-staged validation, rolling migrations, and non-blocking publication

Status: ready-for-agent

Blocked by: #02, #03, #04

Spec: [Reliable, bounded, delta-first SQL synchronization](../spec.md)

## What to build

Unify initial attach, reload, steady-state browser sync, direct peer sync, and scoped table sync on incremental delta-staged validation and guarded delta publication. Support rolling forward schema migrations across peers, remove per-frame IndexedDB `PublicationFence` aborts during concurrent user edits, and bound publication receipt storage.

## Acceptance checks

- [ ] Remove the unvalidated `established` live-exchange bypass in `reconcile_replica`. Enforce `HistoryRecord` primary-key uniqueness, `stable` column immutability, atomic encrypted `envelope` co-write provenance, deterministic `resolve_by` split-envelope resolution, and caller candidate validation incrementally on touched tables and candidate Logical Rows on every sync round (initial, reload, steady-state, and `directReplica`) without cloning or transferring unchanged rows.
- [ ] Fix `TableScope` and `inspect_history` to validate incoming multi-change and chained row deltas cumulatively in dependency order against base + prior staged changes in the batch, and construct `SyncCandidateView` only for touched tables/rows (removing upfront full-DB exports and $O(M \cdot N)$ per-row full-table re-observations).
- [ ] Support rolling schema upgrades in staged reconciliation: when one Replica's `_ofdb_migrations` ledger (version, description, fingerprint) is an exact prefix subset of the peer's and catalog DDL extends cleanly to the superset schema, fast-forward the older Replica's catalog and deduplicate untouched migration ledger inserts; reject only divergent or conflicting same-version migrations.
- [ ] Replace whole-database `ComparePublish` and `publish_local` exports/scans with guarded delta publication: verify base and resulting `HistoryRevision`s from persisted row summaries without loading unchanged Automerge documents, and merge and re-index only mutated rows.
- [ ] Remove per-frame IndexedDB `PublicationFence` transactions during browser publication. Export outbound deltas from one pinned local snapshot so continuous local user writes during an in-flight `ComparePublish` never abort the upload or livelock sync; converge both the remote publication and concurrent local edits cleanly. Prune `ofdb:local:publish-receipts` under bounded capacity/TTL retention.

## Scope and evidence

`db/sql-history`, `db/sql`, `db/sql-wasm`, and `packages/sql` own these changes. Do not retain whole-database fallback paths or unbounded receipt tables. Current `reconcile_replica` bypasses `HistoryRecord` and `validate` whenever `established` is set (allowing split encrypted envelopes in live storage), `stage_history` rejects unequal `_ofdb_migrations` sets (`!left.keys().eq(right.keys())`), `inspect_history` fails on multi-change deltas, `ComparePublish` reconstructs the entire Database ~25 times per 1-row browser edit, and `PublicationFence` runs an IndexedDB transaction per WebSocket frame and aborts uploads on any concurrent user write. Production Storage and SDK adapter checkpoints are covered in ticket 06.
