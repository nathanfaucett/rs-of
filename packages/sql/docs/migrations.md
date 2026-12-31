# Explicit application migrations

Call `Client.migrate()` before using the required schema. Open does not run it.
The Wasm adapter calls the same Rust runner as embedded and remote Rust clients;
TypeScript has no separate execution or history implementation.

```sql
-- migrations/0001_create_entries.sql
CREATE TABLE entries (id UUID PRIMARY KEY, text TEXT);
```

```sql
-- migrations/0002_add_label.sql
ALTER TABLE entries ADD COLUMN label TEXT DEFAULT 'untitled';
```

With Vite, a glob import supplies the files:

```ts
/// <reference types="vite/client" />
import { Database, MigrationError } from "@ofsdk/sql";

const migrations = import.meta.glob("./migrations/*.sql", {
  query: "?raw",
  import: "default",
  eager: true,
});

const database = await Database.inMemory();
const client = database.client();
try {
  const result = await client.migrate(migrations);
  console.log(result); // { currentVersion: 2, appliedVersions: [1, 2] }
} catch (error) {
  if (!(error instanceof MigrationError)) throw error;
  console.error(error.version, error.phase, error.kind, error.outcome);
  throw error;
} finally {
  client.close();
  database.close();
}
```

An already-current call returns `{ currentVersion: 2, appliedVersions: [] }`
for these files.

`MigrationFiles` is a map from path to SQL text. The package does not depend on
Vite; other build tools can supply the same map. A file name is
`<version>_<description>.sql`. The version is a positive `u32`; leading zeros are
permitted. The description contains lowercase ASCII letters, digits, and
underscores. Rust sorts the files by version, so `2_` runs before `10_`. Versions
must be unique; gaps are permitted. Supply all files, not just pending files.
Do not edit applied SQL, including whitespace: history stores SHA-256 of the exact
UTF-8 text. Set `*.sql text eol=lf` in `.gitattributes` to keep the text equal on
all platforms. The runner owns `_ofdb_migrations` (`id UUID PRIMARY KEY`,
`version INTEGER`, `description TEXT`, `fingerprint BLOB`, `execution_time INTEGER`).
Do not change its schema or records. Existing application
tables do not imply applied history. If the database synchronizes, list this table in
its history records, as with each other table:

```ts
import type { HistoryRecord } from "@ofsdk/sql";

const migrationHistory: HistoryRecord = {
  table: "_ofdb_migrations",
  identity: "id",
  envelope: ["version", "description", "fingerprint", "execution_time"],
};
```

An empty map creates no metadata in an
unmigrated database and cannot accept unknown applied versions.

To commit the schema together with other writes, call `migrate` on a transaction:

```ts
const transaction = await client.transaction();
try {
  await transaction.migrate(migrations);
  await transaction.executeRaw("INSERT INTO entries (text) VALUES ('first')");
  await transaction.commit();
} finally {
  transaction.close();
}
```

`Transaction.migrate()` runs all pending versions and never commits. A `Plan`
error changes nothing. After any other error, the transaction cannot commit.
Use it for the first local write to a database that can also receive a restore:
only a database without retained history can be restored.

Rust validates the complete plan before mutations. Comment-only and
semicolon-only SQL are empty batches and fail during `Plan`, as do invalid SQL,
invalid file names, and duplicate versions. Within each decision transaction,
Rust validates the metadata table shape and every stored version and fingerprint.
Colliding schemas, malformed or missing history, changed SQL, and stored versions
absent from the supplied files fail during `History`. Rejection leaves application
schema, data, and history unchanged. The runner does not repair history or treat
fewer files as a downgrade.

With `Client.migrate()`, each migration's schema, data, and completion record commit together. A failed SQL
batch or history insert rolls back that migration and stops the sequence. Earlier
migrations remain committed. `MigrationError` exposes `version`, `phase`, and
`kind` without SQL or data in its message. A commit failure has
`outcome: "unknown"`; rejection does not prove rollback. No automatic retry occurs.
A later explicit call supplies the same files and reads history again.
Client deadlines apply per transaction operation, not to the whole call.

Concurrent calls use existing backend transactions. A competing call sees
completed history or receives a conflict/error; there are no migration locks,
automatic retries, or SQL replay. IndexedDB rejects stale write revisions.
`MigrationError.kind` preserves the Rust query category. Use its fields,
not message matching. A failure returns no partial result;
earlier versions can still be committed. When the application is ready, call
`client.migrate(migrations)` again with all files unchanged. The new decision
transaction reads committed history and skips completed transformations, even if
the earlier completion response was lost. `appliedVersions` includes only versions
applied by the successful invocation, not earlier calls.

Before commit, `outcome` is `undefined`; after a failed commit attempt it is
`"unknown"`, also for a timeout. Only `kind: "conflict"` proves that the version was not
applied, and `outcome` then stays `undefined`. A deadline reports `kind: "timeout"`.
Timeout does not cancel remote work or prove rollback.
The runner releases uncommitted transaction handles, but an issued IndexedDB commit
can finish after the caller stops waiting. Do not delete history or run SQL directly
to recover from an uncertain outcome.

This changes application schema, not physical storage format. Only existing SQL
operations are supported; `ALTER TABLE` is limited to `ADD COLUMN`. There are no
callbacks, automatic down migrations, or table-rebuild helpers. Sync policy is
outside this operation. See the [Rust facade](../../../db/sql/docs/migrations.md)
for the shared contract.
