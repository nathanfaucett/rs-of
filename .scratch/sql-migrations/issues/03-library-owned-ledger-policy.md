# 03: Let the library own the ledger policy in staged sync

Status: ready-for-agent

Work status: open

Blocked by: None (can start immediately)

Spec: [SQL migration files for applications](../spec.md)

## What to build

An application lists only its own tables in its record policy. Migrated databases then stage, restore, and publish correctly.

## Acceptance checks

- [ ] `stage_history` adds the `_ofdb_migrations` policy when both databases have the ledger. It rejects two databases when only one has it.
- [ ] Databases without a ledger behave as before.
- [ ] A caller policy that names `_ofdb_migrations` is invalid. Rust tests no longer declare it.
- [ ] Existing rejection of changed, reverted, and incompatible ledger rows still passes.
- [ ] Two databases with independently applied, equal migrations merge in both directions. Three merge in each order. Each result has one live row for each version, and `client.migrate` applies nothing.
- [ ] Browser tests cover `stageHistory`, `syncReplica`, and `syncDirectReplica` with migrated databases. The caller policy contains only application tables. Cover first upload, clean restore, and an independent merge.
- [ ] `packages/sql/README.md` states that a direct `synchronizeHistory` must not merge independently migrated databases.

## Scope and evidence

`db/sql/src/staged_history.rs` owns this change. `db/sql/tests/initial_merge_history.rs` has the current ledger merge tests. Do not change the wire protocol. Different version sets still fail; [SQL sync ticket 05](../../sql-sync/issues/05-unified-delta-staging-migrations-and-publication.md) owns that behavior.

## Comments
