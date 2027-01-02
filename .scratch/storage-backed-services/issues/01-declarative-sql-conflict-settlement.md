# 01. Add declarative SQL conflict settlement to `ofdb-sql`

Status: ready-for-agent

Work status: open

Blocked by: None (can start immediately)

Milestone: [M4](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Storage-backed services and standard OIDC](../spec.md)

## What to build

Add declarative per-column CRDT conflict settlement strategies to `ofdb-sql` DDL and schema metadata. Supported strategies are:

- `LWW` (default deterministic winner).
- `MIN` (smallest non-null value wins, used for earliest end/expiry/use timestamps and false/revoked flags).
- `INTERSECT` (keeps only entries present in all concurrent JSON list values).
- `CLEAR` (sets empty text, `NULL`, or nil UUID when concurrent values differ).
- `KEEP_CONFLICT` (keeps unresolved conflicts visible to `Client::row_conflicts` and `Client::row_conflict_values`).

`ofdb-sql` applies these strategies automatically and deterministically during history import and apply on both native and browser WASM `Database` backends. Services do not pass conflict callbacks to `Storage` or `data-node`.

## Acceptance checks

- [ ] SQL DDL parses and persists per-column conflict strategies in schema snapshots and history units without version numbers or format shims.
- [ ] Concurrent offline edits to columns with `LWW`, `MIN`, `INTERSECT`, `CLEAR`, and `KEEP_CONFLICT` converge identically on two peers in any sync order, on both native (`db/sql`) and WASM (`@ofsdk/sql`) backends.
- [ ] `KEEP_CONFLICT` leaves divergent values visible through `Client::row_conflicts` and `Client::row_conflict_values` until `Client::resolve_row` resolves them.
- [ ] Declarative strategies express every settlement case currently covered by `services/idp-service/src/ofdb/concurrent_changes.rs` and `services/management-service/src/ofdb/concurrent_changes.rs` without importing service crates.
- [ ] Focused tests for `db/sql-schema`, `db/sql-translator`, `db/sql`, and `@ofsdk/sql` pass.

## Scope and non-goals

- **Owns:** `db/sql-schema`, `db/sql-translator`, `db/sql-engine`, `db/sql-engine-automerge`, `db/sql-engine-redb`, `db/sql-engine-indexeddb`, `db/sql`, `db/sql-wasm`, and `packages/sql`.
- **Deletions:** Remove callback-based `Database::settle_conflicts` once callers move in Tickets 06 and 07.
- **Compatibility:** Change schema and history formats in place at version 1. Reset local development data. Do not add migrations or dual readers.
- **Non-goals:** KV Generation rules, `Storage` transport, or splitting `IdP` SQL schemas (Ticket 07).

## Current evidence and qualification limits

`services/data-node/src/account_stores.rs` imports `idp_service::ofdb::settle` and `management_service::ofdb::settle` directly and runs `Database::settle_conflicts` after syncing `AccountStores`. `db/sql/src/settle_conflicts.rs` only runs when callers invoke it explicitly.

## Comments
