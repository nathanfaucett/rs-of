# @ofsdk/sql

See the [browser persistence handle conventions](../README.md#browser-persistence-handles).

Local SQL over IndexedDB. The package includes generated JavaScript, declarations,
WASM, and the IndexedDB adapter. It has no runtime npm dependencies, server,
identity provider, native module, or Node import. No worker or sync task starts
automatically.

## Read a row

Install the [workspace tools and dependencies](../../README.md#development). From the repository root run `pnpm --filter @ofsdk/sql build`. Use the following in a browser TypeScript workspace consumer. The in-memory database starts empty and is discarded when closed.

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

Run the [browser example](example/README.md) to keep a record across reloads.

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

```text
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
client.withTransaction<T>(action: (transaction: Transaction) => Promise<T>): Promise<T>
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
second. No default deadline is applied. Only a conflict causes an automatic retry. The wrapper imports
the generated WASM declarations directly, including `with_deadline(bigint)` and
`clone_client()`. There is no hand-maintained binding signature interface.

For a table whose primary key is a single UUID column, omit that column or use
`DEFAULT` on insert. Use `RETURNING` to get the generated UUIDv7. Explicit UUID
primary keys are rejected. UUID values in other columns and in composite keys
are still accepted. Use a fresh database if it has legacy UUIDv5 row history.

## Synchronization

Your application owns the transport, authorization and wakeups. See [SQL synchronization in the browser](docs/synchronization.md) for `synchronizeHistory`, `restoreHistory`, `syncReplica` and `syncDirectReplica`.

## Typed reads

`execute(sql, parser, params?)` parses each row with your synchronous function and returns a typed array. See [typed reads](docs/typed-reads.md) for the parser contract, `ExecuteError` and use in a transaction.

## Explicit application migrations

Call `client.migrate(migrations)` with the full ordered list before you use the schema. Open does not run it. See [application migrations](docs/migrations.md) for an example, history rules and commit outcomes.

## Local transaction support

An explicit transaction reads at its starting revision and sees its staged
changes across awaits. If a concurrent commit, such as a sync, changes that
revision, later storage reads and a mutating commit reject with
`kind: "conflict"`. A conflict proves that nothing was applied. Single statements
start again by themselves. For several statements, use `withTransaction`:

```ts
await client.withTransaction(async (transaction) => {
  await transaction.executeRaw("DELETE FROM drafts WHERE id = 1");
  await transaction.executeRaw("INSERT INTO notes (id, text) VALUES (1, 'Ready')");
});
```

It commits when the action resolves, and runs the action again in a fresh
transaction after a conflict, at most 16 times. Do slow work, such as a file
write, before the transaction. With `client.transaction()`, start a fresh
transaction yourself. Rollback discards staged changes.

Any other failed explicit commit returns `CommitError` with `outcome: "unknown"`.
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

See [tagged SQL values](values-and-lifecycle.md#lossless-values).

## Ownership and commit outcomes

See [handle cleanup, change notices, and commit outcomes](values-and-lifecycle.md#ownership-and-commit-outcomes).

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
