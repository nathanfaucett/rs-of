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
| `sql`               | Adds `SqlTranslator` and, with a query backend, `execute_sql` and `Client::migrate`. Typed statements do not require it.                                                                                               |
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

Call `Client::migrate` with the full ordered list before you use the schema. Open does not run it. See [application migrations](docs/migrations.md) for an example, history rules and commit outcomes.

## History synchronization and commit subscriptions

Use `Database::sync_changes()` to observe commits and `Database::history_session()` to exchange history. See [SQL history synchronization](docs/synchronization.md) for features, limits and an example.

## Browser SQL persistence

Use the `indexeddb` feature to persist a database in a browser. See [browser SQL persistence](docs/browser-persistence.md) for setup, transactions, read cost and checked synchronization.
