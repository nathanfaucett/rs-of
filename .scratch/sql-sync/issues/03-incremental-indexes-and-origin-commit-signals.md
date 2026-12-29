# 03. Maintain derived SQL indexes incrementally and isolate commit signals

Status: ready-for-agent

Blocked by: #01, #02

Spec: [Reliable, bounded, delta-first SQL synchronization](../spec.md)

## What to build

Maintain derived SQL indexes incrementally on local writes and incoming sync batches without wiping and rebuilding full tables. Isolate logical SQL commit invalidations and watermarks by commit origin so derived index writes, local sync receipts/journals, and remote-applied sync commits never overflow selection rings or trigger bounce-back syncs.

## Acceptance checks

- [ ] Return `(old_row, new_row)` deltas from `merge_state`, `apply_change`, and `delete_row`, and apply incremental index updates via prefix-seeked B-tree operations on data mutations and sync batches. Run single-pass `rebuild_table` only when catalog table or index DDL changes, and remove redundant `rebuild_table` calls from `mutate_transaction` and `mutate_rows`.
- [ ] Replace the $O(N^2)$ `Vec` unique-key scan in `rebuild_table` and the full-index / full-table linear scans in `unique_key_exists` and `deleted_unique_claim_exists` with ordered `BTreeMap` and prefix B-tree range lookups. Verify on a 10,000-row indexed table that syncing 1 row reconstructs and re-indexes only that 1 row.
- [ ] Tag transactions with commit origin (`LocalClient`, `RemoteSync`, `LocalMetadata`) and filter out derived-index tables and reserved local storage (`ofdb:local:publish-receipts`, `ofdb:local:initial-restore`) from logical invalidation budgets, `change_watermark()`, and `Database.onCommit`.
- [ ] Verify that committing 100 rows on a 3-index table consumes 100 logical row invalidations (not 400 physical keys), writing receipts or journal metadata causes zero `onCommit` wakeups, zero watermark advances, and zero `SqlInvalidation::All` escalations, and `Database.onCommit` still fires for non-empty `LocalClient` and `RemoteSync` data/schema changes.
- [ ] Expose `Database::committed_invalidations` on the public `ofdb-sql` facade to translate captured `ChangeWork` directly into `SyncSelection` (mapping zero changed keys after an established cursor to an empty `SyncSelection::Selected`, and promoting ring gaps/new subscriptions/catalog DDL to appropriate table/catalog discovery).

## Scope and evidence

`db/btree`, `db/sql-engine`, `db/sql-engine-automerge`, and `db/sql` own these changes. Keep derived indexes internal to `sql-engine` behind the public `ofdb-sql` facade. Current `mutate_tables_with_commit` calls `rebuild_table` on every sync batch (wiping all index entries and reconstructing all rows three times with an $O(N^2)$ uniqueness loop), derived index keys exhaust `BATCH_KEYS = 128` early, and `ofdb:local:publish-receipts` writes fall through `committed_invalidations` into `SqlInvalidation::All`. Adapter checkpoint persistence is covered in ticket 06.
