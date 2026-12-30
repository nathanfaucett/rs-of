# SQL migration files for applications

Status: ready-for-agent

Work status: open

## Problem Statement

Logger and Password Manager keep their SQL schema in TypeScript strings (`LOGGER_SCHEMA`, `VAULT_SCHEMA`, `USER_IDENTITY_SCHEMA`). There is no schema version and no path from one schema to the next.

The database library already has a migration runner. Rust owns it in `db/sql/src/migration.rs`, and `@ofsdk/sql` exposes it as `client.migrate()`. It records versions and SHA-256 fingerprints in `_ofdb_migrations`. No application or service calls it. Three gaps make it unsuitable for the applications:

1. **Input is verbose.** The caller builds `{ version, description, sql }` objects. There is no file convention.
2. **It commits too early.** `migrate()` commits each version itself. Password Manager must commit its schema and first vault write together. An earlier commit adds history, and the database can then no longer accept a clean restore.
3. **Staged sync rejects the ledger.** `stageHistory` fails with "History tables do not match record policy" unless each application lists `_ofdb_migrations` in its record policy.

This work supports M2 and M3 in the [product goal](../../docs/goal.md).

## Solution

Use the existing Rust runner. Add plain SQL files as its input, and close the three gaps in the library. Do not add a second migration tool.

An application has one directory for each database schema:

```text
apps/logger/src/lib/store/migrations/0001_create_logger.sql
```

TypeScript passes the Vite glob result directly to the library:

```ts
export const loggerMigrations = import.meta.glob("./migrations/*.sql", {
  query: "?raw",
  import: "default",
  eager: true,
});

await client.migrate(loggerMigrations);
```

Rust lists the files:

```rust
let migrations = ofdb_sql::migrations!["migrations/0001_create_entries.sql"]?;
client.migrate(&migrations).await?;
```

To change a released schema, add the next numbered file.

## User Stories

1. As an application developer, I want each schema change in a `.sql` file, so that I can read and review it as SQL.
2. As an application developer, I want the same file rules and runner in Rust and TypeScript, so that I learn one system.
3. As an application developer, I want to commit the schema and first record together, so that a failed first write leaves an empty database.
4. As a User, I want an empty local database to stay empty until I write or restore, so that I can restore my vault on a new browser.
5. As a User, I want an old app version to refuse a newer database and tell me to update, so that I do not reset good data.

## Implementation Decisions

### 1. File input

- Name each file `<version>_<description>.sql`. The version is a positive `u32`; leading zeros are optional. The description contains lowercase letters, digits, and underscores. Store it unchanged in the ledger.
- Parse names once, in Rust, with `Migration::from_files`. It accepts `(path, sql)` pairs, ignores the directory, sorts by version, and rejects invalid names and duplicate versions as a `Plan` error. The Rust macro and the WASM binding both call it.
- `migrations![...]` is a `macro_rules!` macro over `include_str!`. It returns `Result<Vec<Migration>, MigrationError>`. An explicit list needs no build script, and Cargo rebuilds when a listed file changes. The compiler does not detect new files in a directory macro without one.
- TypeScript accepts `MigrationFiles = Readonly<Record<string, string>>`, a map from path to SQL. This is the exact type of the eager raw Vite glob. A plain object also works, so the package does not depend on Vite. Delete the TypeScript `Migration` interface.
- Add `*.sql text eol=lf` to `.gitattributes`. Fingerprints cover exact bytes, and CRLF checkouts would change them.
- Do not use `IF NOT EXISTS` in migration files. It can hide an unknown existing table.

### 2. Transaction and state

Final public interface, shown for TypeScript. Rust has the same operations.

| Operation                       | Behavior                                                                                              |
| ------------------------------- | ----------------------------------------------------------------------------------------------------- |
| `client.migrate(files)`         | Applies each pending version in its own transaction. No change to current behavior.                   |
| `transaction.migrate(files)`    | Applies all pending versions in the caller's transaction. The caller commits them with its own writes. |
| `database.schemaState(files)`   | Reads only. Returns `"empty"`, `"pending"`, `"current"`, or `"newer"`.                                |

- `empty`: no retained history. `pending`: the ledger is a strict prefix of the files. `current`: the ledger matches all files. `newer`: all files match and the ledger has later versions.
- For `pending` and `current`, `schemaState` also compares the actual tables and indexes with the applied versions. A ledger row from a remote peer is not proof of the schema.
- All other states fail with kind `unsupported`. Examples are retained tables without a ledger, changed SQL, and a different table layout.
- If `transaction.migrate` fails after it starts to apply SQL, the transaction cannot commit.
- Opening a database still never migrates it.
- These operations replace `Database.matchesSchema`, `isSchemaInitialized`, and `withSchemaTransaction`. Delete those methods when the last caller moves.

### 3. Ledger in staged sync

- The library owns the `_ofdb_migrations` record policy. `stage_history` adds it when the databases have a ledger. Reject a caller policy that names this table.
- Keep the existing ledger checks. They already merge equal, independently applied migrations.

### 4. Compatibility

- The project is unreleased. Each application schema starts with one baseline file. Edit that file in place until the first release, as `AGENTS.md` requires. This rule applies to our apps and services. The libraries fully support more versions.
- Existing development databases have no ledger. Reject them and do not convert them. The maintainer accepts a reset of local development data. Also reset the Storage copies. A remote copy without a ledger also fails validation.
- At the first release, freeze the baseline. After that, a file never changes and every schema change adds a file.

### 5. Limit: second migration on a synchronized database

Do not ship version 2 of a synchronized application schema before [SQL sync ticket 05](../sql-sync/issues/05-unified-delta-staging-migrations-and-publication.md) is resolved. That ticket owns upgrades between Replicas at different versions. Until then, a Replica at version 2 cannot stage with one at version 1.

Applications must synchronize with `syncReplica`, `syncDirectReplica`, or the SDK, which use staging for the first merge. A direct `synchronizeHistory` between two independently migrated databases keeps duplicate ledger rows, and the runner then rejects the database.

## Alternatives considered

| Option                                 | Decision                                                                                                                                                   |
| -------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Existing Rust runner with SQL files    | Selected. One implementation for native, remote, and browser clients. The ledger already works with staged sync.                                          |
| Drizzle or Kysely                      | Rejected. Each needs a custom driver and dialect for the `ofdb` SQL subset, has its own ledger that staged sync does not know, and does not cover Rust.    |
| sqlx or refinery                       | Rejected. They target other databases and do not cover the browser. Reuse their embedded, numbered SQL file convention.                                    |
| Rust directory macro                   | Rejected for now. It needs a procedural macro and a build script to detect new files. An explicit list is sufficient.                                      |
| Migrations that call application code  | Rejected. No current need. SQL cannot encrypt data again, so a change to encrypted content needs a separate design.                                       |

## Testing Decisions

Test through `ofdb-sql`, `@ofsdk/sql` browser tests, and the application stores. Do not test the parser through private functions.

| Scenario          | Acceptance                                                                                                                                       |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| Same rules        | Rust and TypeScript accept the same names, sort `2` before `10`, reject duplicates and invalid names, and write the same fingerprint.            |
| Atomic first write | A failed first write or commit leaves the database `empty` and able to restore.                                                                 |
| State             | Each state and each `unsupported` example has a test. `schemaState` does not change the history revision.                                        |
| Sync              | Two independently created application databases merge and stay `current`. Three Replicas do so in each merge order.                               |
| Bundles           | The app build and the Password Manager extension worker both contain the SQL.                                                                    |

## Out of Scope

- **Service schemas.** Services already use `schema.sql` files with `db::ofdb::initialize`. IdP and Management can share one database, so a single ledger with one list per owner does not fit. Decide ledger ownership before services use the runner.
- Upgrades between Replicas at different versions. SQL sync ticket 05 owns this.
- Down migrations, an ORM, a query builder, generated row types, and a migration command-line tool.
- More `ALTER TABLE` support in SQL text. Only `ADD COLUMN` works today.

## Evidence

A temporary crate on commit `d1c98b1d` used the public `ofdb-sql` interface with in-memory databases. It is not in the repository.

- All three application schemas apply through the current runner, and a second call applies nothing.
- `CREATE TABLE`, `ALTER TABLE ADD COLUMN`, and `INSERT` commit in one transaction.
- Staging without a listed ledger fails with "History tables do not match record policy".
- With the ledger listed, two independently migrated databases stage correctly, including with two versions. Three merge in each tested order, and the runner accepts each result.
- Version 1 and version 2 fail to stage with "Incompatible history table schemas".
- Direct import between independently migrated databases succeeds, but the next `migrate` call fails during `History`.
- Vite 8.3.5 includes the raw SQL glob in a library build and in an SSR build with the options that the extension worker uses. Vitest and strict TypeScript accept it.

These checks did not use IndexedDB, the WASM binding, or the real applications.

## Tickets

1. [SQL files as migration input](issues/01-sql-file-input.md)
2. [Atomic migration and schema state](issues/02-atomic-migration-and-schema-state.md)
3. [Library-owned ledger in staged sync](issues/03-library-owned-ledger-policy.md)
4. [Logger migration files](issues/04-logger-migration-files.md)
5. [Password Manager migration files and old interface removal](issues/05-password-manager-migration-files.md)

Tickets 01 and 03 can start immediately.

## Comments
