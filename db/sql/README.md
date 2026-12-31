# ofdb-sql

The SQL facade provides an embedded control handle, `Database`, and a query and transaction `Client` for embedded or remote access. Enable only the features needed by your application.

## Quickstart

Use the repository Rust toolchain and run from the repository root:

```sh
cargo run --locked -p ofdb-sql --features sql,in-memory --example in_memory
```

The example creates a table through the public client and exits without writing a file.

## Features

| Feature             | Capability and requirements                                                                                                                                                                                            |
| ------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `default`           | Empty. Typed statements, schema and value types, the `FromRow` trait, and errors are available without a backend.                                                                                                      |
| `std`               | Uses the Rust standard library and enables standard-library support in values, UUIDs, and the engine if enabled. Does not select a backend.                                                                            |
| `macros`            | Adds `#[derive(FromRow)]` alongside the always-available trait.                                                                                                                                                        |
| `sql`               | Adds `SqlTranslator` and, with a query backend, `execute_sql` and `migrate`. Typed statements do not require it.                                                                                                       |
| `in-memory`         | Adds `Database::in_memory` and an embedded query client on native and browser targets. Enables `std`.                                                                                                                  |
| `redb`              | Adds native file, shared-host, and replica opens, retirement, and native transaction read limits. Enables `std` and shared Redb staging when `validated-history` is also enabled.                                      |
| `indexeddb`         | Adds async `Database::open_indexeddb` and commit subscriptions on `wasm32-unknown-unknown`. Enables `std`. Pair with `validated-history` for browser history sessions.                                                 |
| `postgres`          | Adds `Client::connect_postgres` and `PostgresStatement` on a native Tokio runtime. Enables `std`; independent of `remote`.                                                                                             |
| `libsql`            | Adds file and Hrana HTTP query clients on a native Tokio runtime. Enables `std` independently of `remote`.                                                                                                             |
| `remote`            | Adds the gRPC `Client` with TCP, TLS, and Unix socket connection options. Enables `std`, not a local backend.                                                                                                          |
| `server`            | Exports `Server`. With an embedded backend, adds `Database::serve_tcp`, TLS and mTLS variants, and `serve_unix` on Unix. Enables `std`; does not enable `remote` or select a backend.                                  |
| `sync`              | Adds `Database::sync_changes` for supported backends. Enables `in-memory` and `std`; does not expose history sessions by itself.                                                                                       |
| `validated-history` | Enables `sync` and exports history protocol, session, and candidate types. Adds history exchange, staging, restore, and publication APIs; the available methods and supported stores depend on the target and backend. |
| `native-stage`      | Enables `validated-history`. It does not select Redb; the history dependency already includes native staging support on applicable targets.                                                                            |
| `wasm`              | Enables `validated-history` (and thus `sync` and `in-memory`). With `indexeddb` on `wasm32-unknown-unknown`, adds `Database::inspect_commit_revision`. Does not enable IndexedDB or generate WASM bindings.            |

Run `cargo doc -p ofdb-sql --no-deps --open` to see the Rustdoc guide to
queries, hosting, sync sessions, and publication. Add the features you use to
include their API reference.

Neither handle has a default request deadline. `Client::with_deadline(Duration)` applies to embedded, remote, PostgreSQL, and libSQL queries. A configured native embedded deadline requires a Tokio runtime with time enabled; browser deadlines use platform timers; an untimed embedded query does not require one. A timeout does not prove rollback or guarantee interruption of blocking storage work.

`serve_tcp` and `serve_unix` borrow the embedded database and serve a shared engine clone. The caller owns the database handle and shutdown future. The serving future owns the bound listener until shutdown. The caller owns Unix socket path cleanup. Sync is a separate explicit operation. An interrupted session can leave already-applied batches committed; run sync again to reconcile. SQL transactions use `Client::transaction()` for embedded and remote access. A remote transaction holds one server-side engine transaction across calls; dropping its handle rolls it back. Each execute batch is atomic within the transaction. Commit applies the transaction as one engine operation; rollback discards it. Remote calls do not share a transaction unless they use the same transaction handle.

## Embedded SQL contract

Use `Database` to open the store and its `Client` for SQL, transactions, and
explicit migrations. Successful reads within an explicit transaction see one
revision and its staged writes. Rollback discards those writes. A backend with optimistic
writes rejects a stale mutation instead of replaying it. A migration whose
version is recorded with different contents fails validation before applying
more changes.

Check `Error::kind` for the error category. A failed explicit `commit` sets
`Error::commit_outcome_unknown()` to true, including when the category is
`Timeout`. The caller must read committed state before retrying. A deadline
during a statement inside a transaction does not itself issue a commit. The
error field is local to the SQL client and does not change storage formats or
wire messages.

### Platform limits

- **Native memory** keeps data for the lifetime of the database or its handles.
- **Native file** keeps data across reopen. Blocking storage work can extend
  beyond a configured deadline. Native deadlines require a Tokio timer.
- **Browser IndexedDB** uses platform timers. See
  [browser SQL persistence](#browser-sql-persistence) for read cost,
  durability, and runtime limits.

## PostgreSQL query backend

Enable `postgres` and add `sql` for SQL-text translation. The backend compiles the
shared statements to PostgreSQL SQL with quoted identifiers and bound values.
It does not send requests to an ofdb service or create a local engine. Supported
values are UUID, boolean, signed integer, floating point, text, binary, JSON,
and null. PostgreSQL-specific types, including NUMERIC results from BIGINT sums,
return `Unsupported` rather than silently narrowing values. Existing SQL-parser
limits still apply. Typed statements can express more than SQL-text translation.
PostgreSQL uses its table defaults for omitted values, including UUID keys.
Supply UUID keys explicitly unless the PostgreSQL table has a default.

Each transaction uses a dedicated serializable PostgreSQL connection. Reads use
one snapshot from the first statement and see their own writes. Dropping the
transaction closes its connection and rolls back uncommitted work. A failed
statement, failed translation, or cancelled execution prevents later commit.
PostgreSQL reports serialization failures as `Rejected`. The caller owns any
retry of the complete transaction.

Each client batch uses one transaction. Deadlines return `Timeout`. A lost
commit response or a deadline during commit sets `commit_outcome_unknown()`,
including for client batches. Check committed state before retrying.
CRDT conflict reads validate keys and return empty results. Conflict resolution
and native read limits return `Unsupported`. PostgreSQL is a query backend with
no CRDT history, offline synchronization, or hosting handle.

Connection settings require explicit `sslmode=disable`. Use a private Unix
socket or a trusted TLS tunnel. Set `connect_timeout` in the connection settings
and `Client::with_deadline` for operation deadlines.

Call `Client::migrate` to apply application schema changes. Connecting does not
run migrations. The migration runner reads PostgreSQL catalog metadata and
records each version in the same transaction as the application changes.
Supported DDL includes creating and dropping tables and named indexes, and
adding one column per SQL-text `ALTER TABLE` statement. Typed statements also
support dropping or renaming one column or renaming one table. An unsupported statement fails the migration. Existing
PostgreSQL databases keep their data and must supply matching migration history
to recognize prior migrations. There is no automatic import from embedded
formats and no change to persisted formats or wire protocols.

Run the live tests against a disposable PostgreSQL database with a private Unix
socket. The tests reset fixture tables, including `_ofdb_migrations`.

```sh
OF_TEST_POSTGRES_URL='host=/path/to/socket dbname=of_test user=of sslmode=disable connect_timeout=5' \
  cargo test -p ofdb-sql --no-default-features --features postgres,sql --test postgres -- --include-ignored
```

## libSQL query backend

Enable `libsql` on native Tokio. Add `sql` for SQL text and explicit migrations.
Use `Client::open_libsql` with a file path or `Client::connect_libsql` with a
Hrana v3 HTTP endpoint. Use HTTPS for remote access. HTTP accepts only literal
loopback addresses and an empty token. Use a trusted endpoint that keeps
transaction state in one Hrana stream. The adapter provides no CRDT history,
offline replication, hosting, or native read limits.

Supported values are integer, finite real, text, blob, and null. Tables created
through the facade use SQLite STRICT storage. Typed DDL supports creating and
dropping tables and named indexes, and one add, drop, or rename operation per
ALTER TABLE. SQLite affinity rules apply. Unsupported types and syntax outside
the shared statement subset fail explicitly. Use explicit key values. The
adapter does not synthesize application UUIDs. Native SQLite extensions, embedded
replicas, and alternative remote protocols are outside this contract.

Transactions pin a snapshot on open and see their own writes. A statement
failure, translation failure, or cancelled operation makes the handle
ineligible to commit. Local locking and stale writes return `Rejected`.
The libSQL SDK groups Hrana server and stream errors into a single error
variant, which the facade reports as `Protocol`. Start a fresh transaction
after a stale or expired stream. The adapter never retries a write. Dropped
remote transactions use best-effort rollback and server expiry.

Deadlines return `Timeout`. A blocking file operation can finish after its
caller stops waiting. A lost or timed-out commit response can leave the durable
outcome unknown. Check committed state before retrying. The adapter has no
commit receipt or durable replay. Connect and open occur before a client
deadline is set.

Files use SQLite format 3 and WAL. Use a new file or an existing compatible
STRICT database. Opening a file in a foreign format fails. There is no import, reset, or
fallback to another storage format or protocol. Schema introspection rejects
unsupported table and index definitions. Explicit migrations use a text key
in `_ofdb_migrations`; provide matching libSQL migration records when adopting
an existing namespace. Opening or connecting does not apply application DDL.

Run the network acceptance test against a clean, disposable sqld namespace. The commit fault fixture requires Python 3.

```sh
OF_TEST_LIBSQL_URL=http://127.0.0.1:25880 \
  cargo test -p ofdb-sql --features libsql,sql --test libsql -- --include-ignored
```

## Explicit application migrations

With `sql`, embedded and remote Query Handles use the same Rust runner:

```sql
-- migrations/0001_create_entries.sql
CREATE TABLE entries (id UUID PRIMARY KEY, text TEXT);
```

```sql
-- migrations/0002_add_label.sql
ALTER TABLE entries ADD COLUMN label TEXT DEFAULT 'untitled';
```

```rust,ignore
let migrations = ofdb_sql::migrations![
    "migrations/0001_create_entries.sql",
    "migrations/0002_add_label.sql",
]?;
let result = client.migrate(&migrations).await?;
assert_eq!(result.current_version, 2);
// result.applied_versions contains only versions committed by this call.
```

`migrations!` embeds the files at compile time. Paths are relative to the calling
file. A file name is `<version>_<description>.sql`. The version is a positive `u32`;
leading zeros are permitted. The description contains lowercase ASCII letters,
digits, and underscores. The macro sorts by version, so `2_` runs before `10_`.
An invalid name or a duplicate version is a `Plan` error. Use
`Migration::from_files` for pairs of path and SQL, or `Migration::new` for SQL
without a file.

To commit the schema together with other writes, call `migrate` on a transaction:

```rust,ignore
let mut transaction = client.transaction().await?;
transaction.migrate(&migrations).await?;
transaction.execute_sql("INSERT INTO entries (text) VALUES ('first')", None).await?;
transaction.commit().await?;
```

`Transaction::migrate` runs all pending versions and never commits. A `Plan` error
changes nothing. After any other error, the transaction cannot commit.

Call `migrate` before queries that need the new schema. `Database` construction and
open never run migrations. Supply the complete list each time, in ascending
version order, with unique strictly increasing `u32` versions and nonempty SQL
batches. Version gaps are permitted. Applied SQL is immutable:
SHA-256 fingerprints cover the exact UTF-8 text, including whitespace. Set
`*.sql text eol=lf` in `.gitattributes` to keep the text equal on all platforms.
The complete list is translated before any mutation. Empty, comment-only, and
semicolon-only batches, invalid SQL, duplicate versions, and out-of-order
versions fail during `Plan`, even when the invalid entry is after pending work.

The runner owns the ordinary SQL table `_ofdb_migrations`, with columns
`id UUID PRIMARY KEY`, `version INTEGER`, `description TEXT`,
`fingerprint BLOB` (raw SHA-256), and `execution_time INTEGER` (milliseconds).
Do not change this table or its records in application code or
migration SQL.
History is read in each decision transaction. The runner rejects incompatible
history rather than resetting it or inferring completion from application tables.
An empty list returns version zero without creating metadata on an unmigrated
store; it cannot accept unknown applied versions. Before pending SQL runs, the
runner validates the metadata columns, types, defaults, primary key, and every
stored version and fingerprint. Wrong table shapes, malformed records, duplicate
or missing versions, changed SQL, and history newer than the supplied list fail
during `History`. Rejection preserves application schema, data, and history; it
never repairs metadata or treats a shorter list as a downgrade.

With `Client::migrate`, each pending migration commits its schema changes, data changes, and completion
record in one transaction. Metadata creation belongs to the first such transaction.
A failed batch or history insert rolls back that migration and stops later work;
earlier successful migrations stay committed. An already-current call returns an
empty `applied_versions` list without changing history.

`MigrationError` identifies the phase and, when known, the version. Its `source`
retains the structured query error; Display and Debug omit SQL and values. Do not
log underlying source messages when SQL or data can contain secrets. Any failed
commit has an unknown durable outcome (`commit_outcome_unknown()`); it is not
proof of rollback. There are no automatic retries. A later explicit call must
supply the complete unchanged list and will read history again. Existing Client
and transaction deadlines apply per operation, not to the whole migration list.

Concurrent calls use the backend's existing serialization or stale-revision
rejection. A competing call either sees completed history or returns an error;
there is no migration lock or automatic conflict retry. Storage errors remain
structured query errors, not classifications inferred from message text.

After an error, do not execute the failed SQL directly or remove history. When
ready to try again, explicitly call `client.migrate(&migrations).await` with the
same complete list. The new decision transaction checks committed history and
skips completed transformations, including a commit whose response was lost.
Inspect `current_version` and `applied_versions` on success. A failed invocation
returns an error, not a partial result; it can still have earlier committed
versions. A later successful result lists only that later call's applied versions.

A pre-commit error has `commit_outcome_unknown() == false`. This does not undo
earlier successful versions. Once commit is attempted, any error, including a
conflict or deadline, has an unknown outcome at this API boundary. A timeout does
not cancel remote work or prove rollback. Uncommitted handles are rolled back or
dropped; a remote server cleans up when it observes stream closure. An issued
IndexedDB commit remains observed independently of the waiting caller.

Only existing engine SQL is supported. `ALTER TABLE` supports `ADD COLUMN`, not
rename, drop-column, type changes, or automatic table rebuilds. There are no
callbacks, down migrations, automatic opening upgrades, or physical storage-format
upgrades. Replication and sync policy are outside this operation.

## History synchronization and commit subscriptions

With `sync`, `Database::sync_changes()` returns `std::io::Result<ChangeSubscription>` for supported SQL backends. Use `changed()` to wait for wakeups, `pending()` and `acknowledge()` to track revision-backed invalidations, `merge()` to combine SQL and KV notifications, and `closed()` to observe backend closure. No synchronization runner or task starts automatically. Callers schedule history sessions and provide authorized transport, peer selection, and remote wakeups.

### History sessions

History sessions require `validated-history` (included by `wasm` and `native-stage`). SQL wire **v10** is incompatible with earlier versions. `Database::history_session().exchange(...)` uses file staging for dedicated Replicas and bounded memory staging for other stores, including browsers. It checks caller admission before applying history. On native Redb, `serve_pull` on the same interface delivers a read-only snapshot and returns its exact revision. The caller authorizes admission and supplies a transport that checks each read and send. Use a fresh transport after interruption and reconcile again; earlier complete apply batches can remain committed.

The session also receives first uploads and compare publications, looks up receipts,
and resolves uncertain publications. On browsers, replica reconciliation validates a
private stage, fences publication against local writes, and resolves any pending
operation before staging again. A receipt confirms a commit; SQL v10 completion alone
does not. Receipt records and browser journal encoding retain their existing formats.

```rust,ignore
let mut peer_changes = database.sync_changes()?;
database.history_session().exchange(
    &mut transport,
    &SessionConfig::default(),
    SyncRole::Initiator,
    || async { Ok(()) }, // use real caller admission/cancellation
).await?;
let work = peer_changes.pending();
peer_changes.acknowledge(&work);
```

Selection is not authorization. Restricted history, value, and candidate policies use the table-scoped validated APIs. The engine owns `RowReconciler` history/state capabilities; SQL sync owns protocol units and orchestration. Sessions are not globally frozen or atomic. SQL frames and apply batches are limited to 1 MiB; `max_session_bytes` defaults to 64 MiB, and transports must bound reads before buffering.

**Local notifications cannot observe remote-only commits.** Callers provide authorized remote wakeups/receive delivery or explicitly invoke both sides. Incoming apply wakes local notifications; known history settles without echo. No automatic bidirectional realtime delivery or durable peer cursor is promised.

SQL and KV re-export the same `ChangeSubscription`. Use `sql.sync_changes()?.merge(kv.sync_changes()?)` when one event stream is useful. Merged subscriptions are for observation, not selective logical mapping. Use an independent subscription for each peer and recreate it on reconnect or restart. Subscriptions do not retain storage and are not durable replay.

The committed signal covers backend clones, hosted queries, explicit transactions, conflict resolution, and incoming history. Read-only commits, identical byte writes, failed or rolled-back transactions, and replayed history are silent. Notifications are process-local coalesced invalidations and do not monitor writes outside the shared backend.

## Browser SQL persistence

Browser tests and commit-specific results do not establish a standing release matrix.

Enable `indexeddb` for typed statements, and add `sql` only for SQL-text translation:

```toml
[dependencies]
ofdb-sql = { version = "0.1", default-features = false, features = ["indexeddb", "sql"] }
```

```rust,ignore
let database = ofdb_sql::Database::open_indexeddb("application").await?;
let client = database.client();
client.execute_sql("CREATE TABLE IF NOT EXISTS people (name TEXT PRIMARY KEY)", None).await?;
client.execute_sql("INSERT INTO people VALUES ('Ada')", None).await?;
```

The existing engine and Automerge Row Reconciler execute all statements; IndexedDB
only persists bytes. Catalogs, rows, Tombstones, constraints and derived indexes
commit together in one database-wide native transaction. Logical DDL changes data,
not the physical IndexedDB schema. SQL names use `ofdb:sql:<name>`; KV has a
separate namespace (`ofdb:kv:<name>`). Failed/unsupported opens return errors, never volatile storage.

Explicit transactions pin a revision and see their staged writes across awaits.
A read that needs storage at an unavailable revision returns a conflict. Mutating
commits check the revision again before writing. SQL categorizes storage conflicts
and commit failures as `ErrorKind::Storage`. Rollback and drop discard staging.
A failed SQL statement aborts its explicit transaction. Commit success means
native IndexedDB completion. The adapter continues observing an issued commit
if the caller stops waiting.

Transaction setup reads metadata. Point reads fetch one record and range reads
fetch up to 128 records per page. Broad queries and retained history can still
require substantial I/O and memory. Names are origin-scoped. Private-mode
restrictions, quota, eviction and user-cleared site data apply. See the
[byte adapter](../btree-indexeddb/README.md) for format and lifecycle details.

Window and Dedicated Worker builds do not require a Tokio runtime, native
networking, or Redb. Consumers must provision an adequate Wasm stack; the historical
test harness used 16 MiB. No default-stack guarantee is claimed.

### Browser checked synchronization

Add `validated-history` to `indexeddb` to use `Database::history_session().exchange(...)` for a broad SQL history v10 exchange. The browser WASM binding calls this same canonical session with a caller-supplied byte transport and initiator role by default. The wire protocol carries metadata digests and multi-frame manifests and row inventories; native snapshots, incremental changes, UUID identities, Tombstones and catalog formats are unchanged. Natural and composite primary keys remain immutable and distinct from internal row identities; only a single UUID primary key supplies that identity.

Sessions reuse bounded memory staging (`SessionConfig::max_session_bytes`, default
64 MiB) and existing checked atomic apply. File stage types and stage-directory
methods are native-only, even if `native-stage` is enabled for a browser build.
Transports, peer selection, per-apply authorization/cancellation and remote wakeups
remain caller-owned. An error or canceled session may leave earlier complete
batches committed; discard its transport and reconcile again with a fresh session.
The complete catalog is one atomic apply; data batches retain their existing
atomicity, history checks and derived-index maintenance.

`sync_changes()` includes shared clients, explicit transactions, conflict resolution,
and incoming replication. Issued persistence completion publishes independently
of the caller future, including query deadline expiry or session cancellation.
Failed, rolled-back, read-only, and net byte no-op commits remain silent. Keep one
independent subscription per peer and use `changed()`, `pending()`, and `acknowledge()` to observe committed changes.

Notifications reach handles for the same store in one WASM runtime. Supply
remote wakeups or periodically request All for changes outside that runtime.
Revision checks also protect writes across independent opens. Selected discovery
can use bounded key ranges. Broad discovery and restore can still read large
amounts of history. Point and range reads can make more IndexedDB requests while returning fewer bytes than a full-store snapshot. Sync staging limits apply separately from transaction memory.

`HistorySession::exchange` uses bounded memory staging without a Tokio
runtime. Transports, peer selection, authorization, and remote wakeups remain
caller-owned. SQL and KV share the same subscription type and can merge their
committed-change streams. No task, transport, peer selection, or authorization is
started automatically. Real Window/Worker lifecycle behavior requires explicit
browser qualification.
