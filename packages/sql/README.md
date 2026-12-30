# @ofsdk/sql

See the [browser persistence handle conventions](../README.md#browser-persistence-handles).

Local SQL over IndexedDB. The package includes generated JavaScript, declarations,
WASM, and the IndexedDB adapter. It has no runtime npm dependencies, server,
identity provider, native module, or Node import. No worker or sync task starts
automatically.

## Install the artifact

Copy `ofdb-sql-0.1.0.tgz` and `SHA256SUMS` from the build output into the consuming
checkout, for example under `vendor/`. Check the checksum in that directory and
install the tarball:

```sh
(cd vendor && sha256sum --check SHA256SUMS)
pnpm add ./vendor/ofdb-sql-0.1.0.tgz
```

Commit the tarball and consumer lockfile, or place the same immutable tarball in
an artifact registry. No sibling checkout path is needed. This package is
packable; it has not been published to npm. Version `0.1.0` alone does not identify
a build: retain its checksum. No database format migration is provided.

## Public interface

```ts
Database.open(name: string): Promise<Database>
Database.inMemory(): Promise<Database>
database.client(): Client
database.isSchemaInitialized(sql: string): Promise<boolean>
database.withSchemaTransaction<T>(sql: string, action: (transaction: Transaction) => Promise<T>): Promise<T>
database.close(): void

database.synchronizeHistory(transport: SyncTransport, role?: SyncRole): Promise<SqlHistoryResult>

client.execute<T>(sql: string, parser: RowParser<T>, params?: QueryParams): Promise<T[]>
client.executeRaw(sql: string, params?: QueryParams): Promise<Result[]>
client.transaction(): Promise<Transaction>
client.migrate(migrations: readonly Migration[]): Promise<MigrationResult>
client.clone(): Client
client.withDeadline(milliseconds: bigint): Client
client.close(): void

transaction.execute<T>(sql: string, parser: RowParser<T>, params?: QueryParams): Promise<T[]>
transaction.executeRaw(sql: string, params?: QueryParams): Promise<Result[]>
transaction.commit(): Promise<void>
transaction.rollback(): Promise<void>
transaction.close(): void

type QueryParams = SqlValue[] | { [name: string]: SqlValue }
interface Result { columns: string[]; rows: SqlValue[][] }
type Row = Readonly<Record<string, SqlValue>>
// RowParser<T> accepts Row and returns a synchronous T, not a PromiseLike.
```

`Database.open` accepts non-empty ASCII URI-safe slugs such as `main-db`, `core`,
and `password-manager-v2`. Names contain only letters, digits, `.`, `_`, `~`, or
`-`, and start and end with a letter or digit. Whitespace, escapes, separators,
and path-like names are rejected before WASM loads or IndexedDB opens. Names are
not rewritten.

`database.isSchemaInitialized(sql)` returns false only when the store has no
retained catalog history. It rejects retained history that does not match the
supplied schema. `database.withSchemaTransaction(sql, action)` runs the action
in one transaction, applying the schema first only for a pristine store. Use it
for a first local write so schema and data commit together; a failed or stale
transaction does not overwrite a restore or another local commit.

`database.stageHistory(other, records)` returns a disposable in-memory database
for checking a candidate against application rules. It does not write either
source, bind a Resource, or authorize publication. Close it after inspection.

Use `executeRaw(sql, params?)` for raw results, SQL batches, and commands that
do not return rows. Use `$1` positional or `:name` named parameters.
Deadline milliseconds must be a positive `bigint` within `u64`; `1000n` means one
second. No default deadline or automatic retry is applied. The wrapper imports
the generated WASM declarations directly, including `with_deadline(bigint)` and
`clone_client()`. There is no hand-maintained binding signature interface.

```ts
import { Database } from "@ofsdk/sql";

const database = await Database.inMemory();
const client = database.client();
try {
  await client.executeRaw("CREATE TABLE entries (id INTEGER PRIMARY KEY, text TEXT)");
  await client.executeRaw("INSERT INTO entries VALUES ($1, $2)", [
    { type: "integer", value: "9223372036854775807" },
    { type: "text", value: "YWJj" },
  ]);
  const results = await client.executeRaw("SELECT id,text FROM entries");
  // results[0].rows[0] has the same two tagged values, not JS numbers or guessed blobs.
} finally {
  client.close();
  database.close();
}
```

For a table whose primary key is a single UUID column, omit that column or use
`DEFAULT` on insert. Use `RETURNING` to get the generated UUIDv7. Explicit UUID
primary keys are rejected. UUID values in other columns and in composite keys
are still accepted. Use a fresh database if it has legacy UUIDv5 row history.

## Synchronization

`SyncTransport` provides caller-owned `send(Uint8Array)`, `receive()`, and synchronous `canApply()` methods. Transports must bound each read and every queued frame before buffering. A resolved receive must be a `Uint8Array` no larger than 1 MiB; the binding checks its type and length before allocating or copying. `synchronizeHistory` requires an explicit `canApply` callback; omission or denial rejects before transport use. Use `() => true` only when the caller explicitly needs liveness-only operation. `synchronizeHistory` exchanges SQL history v10. The default role is `"initiator"`; direct test peers can select `"responder"` or pass the approved SDK `connection.role`. The operation calls the canonical Rust history session and resolves only after a complete exchange. It does not implement Storage Hello/Attach framing, token exchange, authorization, or automatic reconnect.

`syncReplica` and `syncDirectReplica` use the SQL history session for restore, first
upload, guarded publication, and recovery. Callers provide the authorized connection
and a validator. A validator can read the private stage but must not change its
history. If a receipt is lost, the next session resolves the original operation
before staging again. It does not resend the old candidate.

`restoreHistory(transport, signal, tag)` uses the read-only SQL v10 initiator, stages remote history in memory, then publishes it with a local-only tag in one IndexedDB transaction. The destination must have no retained catalog history. A concurrent write invalidates the publish snapshot. An aborted signal or a required `canApply` callback that does not return `true` stops publication before commit. `initialRestoreIsEligible()` is a preflight only. `initialRestoreTag()` reads the saved tag after reopen. `replaceInitialRestoreTag(expected, tag, canApply)` atomically sets or updates the same tag if the previous bytes match. On IndexedDB revision conflicts it retries a bounded number of times, always comparing the original expected tag. `canApply` is required and must return `true` before each commit. A commit already issued to IndexedDB can finish. The tag does not enter SQL history. The engine reserves `ofdb:local:initial-restore` for this metadata.

`synchronizeHistory` uses the existing defaults internally: 64 units per frame and 64 MiB for `maxSessionBytes`. Staging is bounded in memory. This browser operation needs no staging directory, native filesystem, or Tokio runtime. A failure rejects with `SqlError`, retaining the exposed WASM message and original cause. The required synchronous `canApply` must return `true` before each local batch and again before its commit, even when the last frame was already received. Commits already issued to IndexedDB can finish. An interrupted session can retain earlier complete apply batches; use a fresh transport to reconcile again.

Opening and synchronizing an existing IndexedDB database does not delete data, change its physical schema, or migrate the vault format. Neither operation starts automatically or provides continuous delivery.

## Typed reads

`Client.execute(sql, parser, params?)` and `Transaction.execute(sql, parser, params?)`
parse a single statement result. Use them with `SELECT` or a write with
`RETURNING`. The parser must be synchronous. Its return type determines the
array element type. Import `Row`, `RowParser`, and `ExecuteError` from either `@ofsdk/sql`
or `@ofsdk/sql/browser`. `Database` has no query methods.

The parser receives all projected columns keyed by their exact, case-sensitive
result names. Projection order does not change field meaning. Names such as
`__proto__`, `constructor`, and `prototype` remain own data properties, not
prototype changes. Names are those returned by `executeRaw`; `execute` does not
add SQL alias support to the engine. Cells retain their `SqlValue` tags. Missing
columns stay absent; SQL NULL stays `{ type: "null" }`. No values are unwrapped,
converted, or replaced with defaults.

The parser owns required fields, extra fields, nullability, renaming, conversions,
and domain checks. For example, an application can read a count without
converting it through a JavaScript number:

```ts
import { Database } from "@ofsdk/sql";

const database = await Database.inMemory();
const client = database.client();
try {
  await client.executeRaw("CREATE TABLE entries (id INTEGER PRIMARY KEY)");
  await client.executeRaw("INSERT INTO entries VALUES (1)");
  const counts = await client.execute("SELECT COUNT(*) FROM entries", (row) => {
    const cells = Object.values(row);
    if (cells.length !== 1 || cells[0]?.type !== "integer") {
      throw new TypeError("expected one tagged count");
    }
    return { count: BigInt(cells[0].value) };
  });
  console.log(counts); // [{ count: 1n }]
} finally {
  client.close();
  database.close();
}
```

To use an application schema library, pass a synchronous parser such as
`(row) => schema.parse(row)` for Zod or `(row) => v.parse(schema, row)` for
Valibot. The application supplies the library. Integers remain i64 decimal
strings, floats remain exact bit strings, blobs remain base64, and JSON retains
nested lossless tags until the
parser explicitly converts them. Text and UUID stay distinct.

Rows are parsed in result order. Zero rows return `[]` without calling the
parser, so schema-required fields are **not checked** against column metadata
for an empty result. The first parser failure rejects the entire call; no partial
array is returned and no automatic retry occurs.

`ExecuteError` extends `SqlError` (`kind: "query"`). Its `reason` is:

- `"result-count"`: execution returned zero or multiple statement results.
- `"duplicate-column"`: exact duplicate column names, even with zero rows.
- `"parser"`: the parser threw; `rowIndex` is zero-based and `cause` is the
  original thrown value. For mapping errors, `rowIndex` is `undefined`.

Use these fields, not message matching. Package-generated mapping and parser
messages contain no SQL, column names, or cell contents. **Parser causes can
contain sensitive data. Do not log them automatically.** Existing execution and
transport-validation errors are unchanged and occur before application parsing.

Result-count checks and parsing happen **after execution**. `execute` is not a
read-only guard or a pre-execution batch guard. A rejected batch or parser does
not undo completed writes. Use `executeRaw` for batches and
lossless data transfer. Neither method commits, rolls back, or closes a caller's
transaction.

### Typed reads in a transaction

Transactions use the same parser, parameters, tagged cells, and `ExecuteError`
contract as clients. They can read their own pending writes. Each execution uses
the inherited client deadline and the existing one-operation-at-a-time rule.
Parsing runs after that Query Operation; it does not extend the execution deadline.

```ts
import { Database, ExecuteError } from "@ofsdk/sql";

const database = await Database.inMemory();
const client = database.client();
try {
  await client.executeRaw("CREATE TABLE entries (id INTEGER PRIMARY KEY, text TEXT)");
  const transaction = await client.transaction();
  try {
    await transaction.executeRaw("INSERT INTO entries VALUES ($1, $2)", [
      { type: "integer", value: "1" },
      { type: "text", value: "YWJj" },
    ]);
    const entries = await transaction.execute(
      "SELECT id,text FROM entries WHERE id = :id",
      (row) => {
        if (row["id"]?.type !== "integer" || row["text"]?.type !== "text") {
          throw new TypeError("invalid entry");
        }
        return {
          recordId: BigInt(row["id"].value),
          ciphertext: row["text"].value,
        };
      },
      { id: { type: "integer", value: "1" } }
    );
    // Inferred: { recordId: bigint; ciphertext: string }[].
    console.log(entries.length);
    await transaction.commit();
  } catch (error) {
    if (error instanceof ExecuteError) {
      // Parsing/mapping did not consume the transaction or discard its writes.
      // This application chooses explicit rollback instead of continuing.
      await transaction.rollback();
    }
    throw error;
  } finally {
    // Also discards pending work if execution failed before commit.
    // A failed commit has an uncertain outcome; close does not prove rollback.
    transaction.close();
  }
} finally {
  client.close();
  database.close();
}
```

A parser failure returns no partial array. Prior work and writes from the failed
statement remain pending. The caller can continue, commit, roll back, or close.
A result-count failure also leaves the transaction open, but the whole batch has
already executed. It is not safe to assume no writes occurred or to retry it
automatically. `commit()` and `rollback()` consume the transaction; later
`execute` calls reject as closed. Closing during execution does not cancel that
execution; it releases the handle after the in-flight call settles.

## Explicit application migrations

Call `Client.migrate()` before using the required schema. Open does not run it.
The Wasm adapter calls the same Rust runner as embedded and remote Rust clients;
TypeScript has no separate execution or history implementation.

```ts
import { Database, MigrationError } from "@ofsdk/sql";

const migrations = [
  {
    version: 1,
    description: "create entries",
    sql: "CREATE TABLE entries (id UUID PRIMARY KEY, text TEXT)",
  },
  {
    version: 2,
    description: "add label",
    sql: "ALTER TABLE entries ADD COLUMN label TEXT DEFAULT 'untitled'",
  },
];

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
for this list.

`Migration` has a `version` number (unique `u32`, strictly increasing across the
list), a nonempty `description` label, and a nonempty `sql`
batch. Supply the full list in ascending version order, not just pending entries.
Do not edit applied SQL, including whitespace: history stores SHA-256 of the exact
UTF-8 text. The runner owns `_ofdb_migrations` (`id UUID PRIMARY KEY`,
`version INTEGER`, `description TEXT`, `fingerprint BLOB`, `execution_time INTEGER`).
Do not change its schema or records. Existing application
tables do not imply applied history. An empty list creates no metadata in an
unmigrated database and cannot accept unknown applied versions.

Rust validates the complete plan before mutations. Comment-only and
semicolon-only SQL are empty batches and fail during `Plan`, as do invalid SQL,
duplicate versions, gaps, and invalid ordering. Within each decision transaction,
Rust validates the metadata table shape and every stored version and fingerprint.
Colliding schemas, malformed or missing history, changed SQL, and stored versions
absent from the full list fail during `History`. Rejection leaves application
schema, data, and history unchanged. The runner does not repair history or treat
a shorter list as a downgrade.

Each migration's schema, data, and completion record commit together. A failed SQL
batch or history insert rolls back that migration and stops the sequence. Earlier
migrations remain committed. `MigrationError` exposes `version`, `phase`, and
`kind` without SQL or data in its message. A commit failure has
`outcome: "unknown"`; rejection does not prove rollback. No automatic retry occurs.
A later explicit call supplies the same complete list and reads history again.
Client deadlines apply per transaction operation, not to the whole list.

Concurrent calls use existing backend transactions. A competing call sees
completed history or receives a conflict/error; there are no migration locks,
automatic retries, or SQL replay. IndexedDB rejects stale write revisions.
`MigrationError.kind` preserves the Rust query category. Use its fields,
not message matching. A failure returns no partial result;
earlier versions can still be committed. When the application is ready, call
`client.migrate(migrations)` again with the full unchanged list. The new decision
transaction reads committed history and skips completed transformations, even if
the earlier completion response was lost. `appliedVersions` includes only versions
applied by the successful invocation, not earlier calls.

Before commit, `outcome` is `undefined`; after any failed commit attempt it is
`"unknown"`, including a conflict or timeout. A deadline reports `kind: "timeout"`.
Timeout does not cancel remote work or prove rollback.
The runner releases uncommitted transaction handles, but an issued IndexedDB commit
can finish after the caller stops waiting. Do not delete history or run SQL directly
to recover from an uncertain outcome.

This changes application schema, not physical storage format. Only existing SQL
operations are supported; `ALTER TABLE` is limited to `ADD COLUMN`. There are no
callbacks, automatic down migrations, or table-rebuild helpers. Sync policy is
outside this operation. See the [Rust facade](../../db/sql/README.md#explicit-application-migrations)
for the shared contract.

## Local transaction support

An explicit transaction reads at its starting revision and sees its staged
changes across awaits. If a concurrent commit changes that revision, later
storage reads can fail with a storage conflict. Start a fresh transaction to
read again. Rollback discards staged changes. A stale mutating commit fails.
A failed explicit commit returns `CommitError` with `outcome: "unknown"`.
Check `kind` for the error category. After a timeout or lost completion,
reopen and compare the stored record and its revision with the intended save.
Keep the draft and its original identity while the outcome is unknown. A read
of the old revision while the write can still finish does not prove rollback.

Browser persistence is scoped to the origin and subject to quota and eviction.
Transaction setup reads metadata only. SQL reads fetch the requested physical
keys and ranges in pages of up to 128 records. Reads can still scan a catalog,
load the retained history of a selected row, or scan rows for a broad query.
There is no browser transaction byte or heap limit. Commit notifications are
limited to one runtime. Native support and its limits are documented in the
[SQL facade guide](../../db/sql/README.md#platform-limits).

## Lossless values

Parameters and results use the existing owner codec,
`ofdb_kv::{parse_value, encode_value}`. SQL does not implement another Rust codec.
The TS boundary validates input and output; Rust validates parameters again.
Plain values, unknown fields/tags, malformed payloads, overflow, and undefined
values are rejected, not coerced. The SQL engine still checks schema constraints.

| `type`    | `value`                                                                                 |
| --------- | --------------------------------------------------------------------------------------- |
| `null`    | Omit this field entirely                                                                |
| `bool`    | Boolean                                                                                 |
| `integer` | Signed i64 decimal string, e.g. `"-9223372036854775808"`                                |
| `float`   | Exact IEEE-754 bits: 16 hexadecimal digits, e.g. `"8000000000000000"` for negative zero |
| `text`    | String, including empty or base64-looking text                                          |
| `blob`    | Standard padded base64 string, including `""` for empty bytes                           |
| `uuid`    | Hyphenated UUID string; output is canonical lowercase                                   |
| `type`    | `Null`, `Type`, `Uuid`, `Bool`, `Integer`, `Float`, `Text`, `Json`, or `Blob`           |
| `json`    | A tagged `JsonValue`, described below                                                   |

`JsonValue` uses `{type:"null"}`, `{type:"bool",value:boolean}`,
`{type:"string",value:string}`, `{type:"i64",value:decimalString}`,
`{type:"u64",value:decimalString}`, `{type:"f64",value:hexBits}`,
`{type:"array",value:JsonValue[]}`, or
`{type:"object",value:{[key:string]:JsonValue}}`. Numbers nested in JSON never pass
through a JS number. Object keys, including `$number`, remain ordinary keys. This
is the KV owner's collision-free tagged JSON format, **not** the SQL CLI's
`$number` shorthand. Output normalizes representations; it preserves values and
types, not the input spelling of numbers or UUIDs. The transport accepts all
float bit patterns; database arithmetic is not a bit-preservation operation.

## Ownership and commit outcomes

Use `Database.onCommit` for coalesced wakeups after IndexedDB confirms a change. Delivery is asynchronous. Use `Database.onLocalCommit` to observe only writes made by a client of this store, for example to schedule an upload.
Subscribe before the first view read and reread current data on wakeup. The same
store wakes across tabs and workers that share browser storage. Notices carry
no SQL payloads. The reader checks the stored revision at subscription, on
wakeup, and on page focus, page show, or return to a visible tab. Rollback,
failed persistence, and unchanged transactions leave the revision unchanged.
Call the returned function to unsubscribe. Closing the database stops its
subscriptions. Independently owned clients can still read and write. Workers
can call `checkForCommits()` on a host wake event to check for missed notices.

For a view that stays open, keep the subscription and handles together:

```ts
import { Database, type Result } from "@ofsdk/sql";

async function watchView(name: string, render: (rows: Result[]) => void) {
  const db = await Database.open(name);
  const client = db.client();
  let active = true;
  const refresh = async () => {
    const rows = await client.executeRaw("SELECT id FROM items");
    if (active) render(rows);
  };
  const stop = db.onCommit(() => void refresh().catch(console.error));
  const close = () => {
    active = false;
    stop();
    client.close();
    db.close();
  };
  try {
    await refresh();
    return close;
  } catch (error) {
    close();
    throw error;
  }
}
```

Call the returned close function when the view ends.

- Each database, client, clone, deadline client, and transaction is an owned
  handle. Close each handle in `finally`. `close()` is idempotent.
- A database can close while its clients remain usable. A client can close while
  its independently owned transactions or clones remain usable.
- Closing rejects new operations immediately. An in-flight call retains its Rust
  handle until it settles, then releases it. Closing does not cancel that call.
- A transaction permits one operation at a time. Concurrent execute, commit, or
  rollback attempts reject with a busy error, without consuming the transaction.
- `commit()` and `rollback()` consume the transaction once started, including on
  failure. Reuse rejects as closed. Closing an uncommitted transaction discards its
  pending writes; it does not commit them.
- Resolved `commit()` means the native IndexedDB transaction completed. A started
  commit that rejects throws `CommitError` with `outcome: "unknown"` and an
  underlying `cause`. Reopen and read before retrying. Timeout, page termination,
  or a lost completion callback is not proof of rollback. Other operations throw
  `SqlError`; raw WASM failures currently use its `internal` category.
- The page can stop after native commit but before the caller sees completion.
  No API can report an outcome to a page that no longer exists.

## Browser and bundler requirements

Use a browser realm with WebAssembly, BigInt, ES modules, and IndexedDB. Use an
origin that permits IndexedDB. Storage can still be denied, evicted, or deleted;
this is not backup or protection against OS/browser data loss.

The WASM build reserves a **16 MiB linear stack**. This is required by the tested
SQL transaction workload, not a measured minimum. The default stack trapped.
The stack is built into the artifact; consuming apps need no Rust configuration.

The package works in Window and a dedicated module Worker. There is no automatic
worker: create one with `new Worker(new URL('./worker.js', import.meta.url),
{type:'module'})`. Import `@ofsdk/sql` inside the worker and close its handles before
termination. Test/build budgets must also bound worker startup and shutdown.

TypeScript consumers must include `ESNext.Disposable` in `compilerOptions.lib`
(along with their normal ES and DOM libraries), because the generated WASM
declarations expose optional disposal methods. Runtime disposal through this
wrapper uses `close()` and does not require `Symbol.dispose`. TypeScript `5.9.3`
is tested without `skipLibCheck`.

Vite `8.3.5` consumes the root ESM export and emits WASM assets for both Window and
Worker. `@ofsdk/sql/browser` is the prebuilt browser ESM export: serve it with the
adjacent `pkg/` directory intact. Do not inline the generated module without also
rewriting/copying its WASM asset URL. Serve `.wasm` as `application/wasm`; CSP must
permit the modules, worker if used, and WebAssembly compilation. A failed WASM
fetch can be retried in the same realm. No Node polyfills are needed.

## Rebuild and qualify

Use Rust `1.100` with `wasm32-unknown-unknown`, Node `26.5.0`, and the pnpm version in the root `package.json`.
`wasm-pack` `0.13.1` is an exact package dev dependency. `Cargo.lock` pins
wasm-bindgen `0.2.130`. `pnpm-lock.yaml` pins JS build dependencies. Run from the
repository root:

```sh
pnpm install --frozen-lockfile
pnpm --filter @ofsdk/sql run build
pnpm --filter @ofsdk/sql exec playwright install chromium
pnpm --filter @ofsdk/sql test
pnpm --filter @ofsdk/sql run test:package
```

`build` compiles `db/sql-wasm` independently of KV. It uses a release build, a fixed 16 MiB stack, the lockfile, and no wasm-opt
step. An existing `CARGO_TARGET_DIR` can be used to share build dependencies.
`BROWSER_PATH` can select an existing Chromium executable. Each browser test is
bounded to 30 seconds. `test:package` packs the tarball, writes `artifacts/SHA256SUMS`, installs
it offline into an isolated consumer, checks installed declarations, builds with
Vite, then repeats the real-browser suite. Installed declaration checks cover
the root, browser, and SQL-only raw entry points. To repeat the packed browser suite with the prebuilt
entry point, use `SQL_TEST_ENTRY=@ofsdk/sql/browser pnpm --filter @ofsdk/sql run test:package`.
The pack command uses an explicit output name for the documented tarball.
It replaces only its generated
`artifacts/consumer/` directory.

Output: `packages/sql/artifacts/ofdb-sql-0.1.0.tgz`. The raw binary is
`packages/sql/pkg/ofdb_sql_wasm_bg.wasm`. The browser suite also covers SQL history v10 synchronization between IndexedDB Databases. Application-level remote synchronization is not covered by this package suite. This qualification does not include other browser engines, continuous delivery, or multi-Device convergence.

`Database.syncReplica(peer, options)` runs one authorized browser exchange through the Rust SQL facade. The peer adapter supplies named lookup, ordered byte frames, pinned revisions, and exact publication receipts. The caller supplies wakeups, an active-session fence, and any application history policy and validator. Every exchange, including one with an established destination, pulls only the rows that differ from the pinned peer snapshot, then stages and validates them privately before publication. A replica stores a checkpoint for each peer in IndexedDB, so the next exchange, also after a reload, compares only the rows that changed. A missing or stale checkpoint causes a full compare. A large replica moves to and from Storage in several sessions and upload parts, each within the 64 MiB session budget. A multipart upload is not atomic: an interrupted upload leaves the earlier parts on the peer, and the next exchange completes it. A direct peer receives an upload in one session, so its validator sees every row. A write to Storage during a paged pull does not restart it: the next pass compares the rows changed since the last one began. A direct peer gives no change position, so a write to it during a paged pull fails the round. The validator reads an overlay view: the local database with the staged rows. Local writes that commit during a publication do not abort it; the adapter reconciles them into the local replica and a later exchange uploads them. If a merge receipt is lost, it retains only the publication tuple in local SQL metadata. A later call resolves the exact operation before pulling current history; it does not replay the candidate.

Call `Database.syncDirectReplica(connection, { scope, peerKey, records, validate })` on each of two IndexedDB handles. The caller admits the ordered connection, selects the handle and scope, and supplies the authenticated remote key. Both sides must select the same scope. The SQL owner uses that connection for one exchange; it does not discover peers, choose a fallback, or bind an application vault. The validator must reject invalid stages by throwing. Both sides apply the record policy. Pull reads one snapshot per discovery page, so a concurrent write on the serving side can fail the exchange; retry it. Compare publication commits history and its receipt together. After an interrupted compare, retry from the original initiator with the same scope and peer key to resolve the receipt.
