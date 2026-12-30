# 02: Migrate in a transaction and read the schema state

Status: ready-for-agent

Work status: open

Blocked by: #01

Spec: [SQL migration files for applications](../spec.md)

## What to build

An application can apply its schema and first record in one commit. It can also check a database before use, without a write.

## Acceptance checks

- [ ] `transaction.migrate(files)` in Rust and TypeScript applies all pending versions and their ledger rows in the caller's transaction. It never commits. `client.migrate` uses the same code for each version.
- [ ] After a failure that can leave partial migration work, `commit` rejects. A `Plan` failure leaves the transaction usable.
- [ ] In IndexedDB, a failed action, rollback, or failed commit leaves the database `empty`. `initialRestoreIsEligible()` stays true and the history revision does not change.
- [ ] A restore or another tab that commits first makes the stale first write fail. It does not overwrite the other data.
- [ ] `database.schemaState(files)` returns the four states in the spec. It works for in-memory and IndexedDB databases and does not change the history revision. Redb returns `unsupported`, as the restore check does now.
- [ ] `schemaState` fails with kind `unsupported` for retained tables without a ledger, changed SQL, a missing version, an extra or changed table or index, and a valid ledger on a different schema.
- [ ] A database with equal catalog definitions from a merge returns `current`.
- [ ] The comparison is in Rust. The WASM binding only converts values.
- [ ] Both SQL package READMEs describe the operations.

## Scope and evidence

`db/sql`, `db/sql-wasm`, and `packages/sql` own this change. Port the cases in `packages/sql/browser-tests/schema-initialization.test.ts` to the new operations. Applications still use `isSchemaInitialized` and `withSchemaTransaction`, so tickets 04 and 05 move them before ticket 05 deletes the old methods.

## Comments
