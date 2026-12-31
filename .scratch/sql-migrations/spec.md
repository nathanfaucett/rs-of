# SQL migration files for applications

Status: ready-for-agent

Work status: resolved

## Problem Statement

Logger and Password Manager keep their SQL schema in TypeScript strings. The library already has a migration runner: it runs SQL and records it in the ordinary table `_ofdb_migrations`. No application uses it, because the input is verbose and it cannot run inside an application transaction.

This work supports M2 and M3 in the [product goal](../../docs/goal.md).

## Solution

Put each schema in numbered `.sql` files and run them with the existing runner:

```ts
const migrations = import.meta.glob("./migrations/*.sql", {
  query: "?raw",
  import: "default",
  eager: true,
});
await client.migrate(migrations);
```

```rust
client.migrate(&ofdb_sql::migrations!["migrations/0001_create_entries.sql"]?).await?;
```

## Implementation Decisions

- A file name is `<version>_<description>.sql`. The version is a positive `u32`. The description contains lowercase letters, digits, and underscores. Rust parses names once for both languages, sorts by version, and rejects invalid names and duplicate versions.
- TypeScript accepts a map from path to SQL. This is the type of the Vite glob, but the package does not depend on Vite. Rust uses a `macro_rules!` list over `include_str!`.
- `client.migrate` keeps its current behavior. Add `transaction.migrate`, which runs the same code in the caller's transaction. Password Manager needs it to commit its schema and first record together.
- `_ofdb_migrations` is an ordinary table. Sync must not have code for it. `stage_history` has such code today; ticket 04 deletes it.
- Two databases can run the same file before they first merge. The merged table then has two equal rows for one version. The runner reads equal rows as one, so no sync code has to remove them. Ticket 04 makes this change. Rows with the same version and different SQL still fail in the runner.
- The existing rule applies: an application lists every synchronized table in its history records, so it lists this one too.
- Applications add no schema state checks. `migrate` already rejects history that does not match the files.
- Keep one file for each application schema and edit it in place until the first release. Reset local development data and its Storage copies after a change.
- Add `*.sql text eol=lf` to `.gitattributes`, because the runner fingerprints the exact text.

## Out of Scope

- New sync behavior. [SQL sync ticket 05](../sql-sync/issues/05-unified-delta-staging-migrations-and-publication.md) owns merges between databases at different versions.
- Service schemas, down migrations, an ORM, generated types, and a command-line tool.

## Evidence

A temporary crate on commit `d1c98b1d` used in-memory Rust databases. All three application schemas ran through the current runner. Databases that ran the same files independently merged through `stage_history` when the records listed `_ofdb_migrations`. With a one-line change to the runner that ignores equal rows, a merge without the special code worked. Only the four tests that assert that code failed. The Vite glob worked in library, SSR, Vitest, and strict TypeScript checks. IndexedDB, the WASM binding, and the real applications were not tested.

## Tickets

1. [Run SQL files](issues/01-run-sql-files.md)
2. [Logger](issues/02-logger.md)
3. [Password Manager](issues/03-password-manager.md)
4. [Delete the migration code from sync](issues/04-delete-migration-code-from-sync.md)

## Comments

The first version added a schema state interface and a library-owned sync policy. The maintainer rejected both: migrations are a tracking table and code that runs scripts.
