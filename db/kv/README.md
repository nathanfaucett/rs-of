# ofdb-kv

`ofdb-kv` is a KV-only facade with an embedded `Database` and a query/transaction `Client` for embedded or remote access.

## Quickstart

Use the repository Rust toolchain. Run the [in-memory example](examples/in_memory.rs) from the repository root.

```bash
cargo run --locked -p ofdb-kv --features in-memory --example in_memory
```

The example writes and reads values, commits a transaction, and checks the result of a prefix scan. It exits without writing a file.

## Features

| Feature     | Capability and requirements                                                                                                                                                                                  |
| ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `default`   | Empty. Value and error types are available without a backend.                                                                                                                                                |
| `std`       | Marker with no additional public API or dependency features. Backend features enable it.                                                                                                                     |
| `in-memory` | Adds `Database::in_memory` and an embedded query client. Enables `std`.                                                                                                                                      |
| `redb`      | Adds native file and shared-host opens and store retirement. Enables `std`.                                                                                                                                  |
| `indexeddb` | Adds `Database::open_indexeddb` and `KvEntry` on `wasm32-unknown-unknown`. Enables `std`; combine with `sync` for browser history exchange.                                                                  |
| `remote`    | Adds the gRPC `Client` and remote transactions, including Unix socket connections on Unix. Enables `std`, not a local backend.                                                                               |
| `server`    | Enables `remote` and exports `Server`. With an embedded backend, adds TCP, TLS, client-CA TLS, and Unix socket hosting.                                                                                      |
| `sync`      | Enables `in-memory` and `std`. Adds history exchange, snapshot, selection, and validation APIs and local change subscriptions for supported backends. In-memory handles do not provide change subscriptions. |
| `wasm`      | Enables `sync`; adds no separate facade methods. Does not enable `indexeddb` or generate WASM bindings.                                                                                                      |

## Queries and transactions

`Client` provides `get`, `set`, `delete`, `scan`, `scan_prefix`, and `scan_all` for both embedded and remote stores. `Client::transaction()` provides the same operations on one transaction, with explicit `commit` and `rollback`, for embedded and remote stores. `Database` constructs and controls the embedded store; use `Database::client()` for queries and transactions. Values use the shared `ofdb-value::Value` type. It supports primitives, blobs, and nested JSON objects and arrays. Automerge reconciles nested values; concurrent edits to different map fields can merge, while concurrent scalar edits can produce a conflict. Expiry is an optional absolute millisecond deadline. Reads and scans use the local process clock for embedded access and the host clock for remote access. Callers do not provide clocks or timestamps.

A standalone write commits as one local transaction. Standalone reads and scans use one read transaction each. Operations inside a client transaction share one transaction and become durable together on commit. Remote calls outside a transaction are independent; a lost write response does not prove that the operation failed. Dropping an uncommitted remote transaction rolls it back when the server observes stream closure.

Deleting an existing key records a tombstone. Setting the key again starts a new
generation greater than the tombstone, even if the local clock is behind.
Edits to older generations cannot replace the recreated value.
Expired values are hidden from reads and scans. Expiry does not write a
tombstone or schedule work.

A failed commit consumes the transaction. A commit rejected as
`ErrorKind::Conflict` publishes none of its writes. Open a fresh transaction and
read the current state before retrying. The in-memory backend reads current
committed values and rejects pending writes if another transaction committed
writes since it began. A dedicated Redb database serializes writers at
transaction admission. Shared Redb and browser IndexedDB can reject stale
writes at commit.

Create an embedded client with `Database::client()`. It shares storage with the database and remains usable after the database handle is dropped. `Database::open(path)` uses the `ofdb-kv` Redb table; `Database::open_with_table(path, name)` selects a table for existing Redb integrations. `Database::open_existing(path)` and `Database::open_existing_with_table(path, name)` validate an existing database without creating files or tables. A remote client connects eagerly with `Client::connect` or `Client::connect_unix`. `Client::with_deadline(Duration)` configures a deadline for embedded or remote queries; no deadline is set by default. Configured native embedded deadlines require a Tokio runtime with time enabled; browser deadlines use platform timers. A timeout does not prove rollback or guarantee interruption of blocking storage work.

Recreate development stores that use the previous KV document layout. Errors use the facade's `Error` and `ErrorKind` types; they do not expose Tonic statuses. Local storage errors and remote server responses retain KV categories through structured error details, not message parsing. Timeout and transport failures remain distinct from query failures. A lost write response does not prove that the write failed.

## Browser IndexedDB synchronization

Browser tests and commit-specific results do not establish a standing release matrix.

With `indexeddb,sync` on `wasm32-unknown-unknown`, open the database with
`Database::open_indexeddb(name).await?` and call `Database::exchange_history`.
Browser adapters can own `Rc`; no Tokio runtime or automatic replication task
is required. The [TypeScript wrapper](../../packages/kv/README.md#browser-synchronization)
exposes the same checked exchange over caller-supplied byte frames.

`sync_changes()` observes durable changes across handles for the same database
in one WASM runtime, including incoming history. The IndexedDB completion
observer publishes even when the caller drops an issued commit. Cancellation
before issue discards staged writes. After issue, the commit can still succeed.
Rollback, conflict, byte no-ops, and known replay stay silent.

Tabs and workers receive broad reread hints after successful commits. Read
current data in a fresh transaction. Call `refresh_commit_hints().await` before
capturing selected work to detect an IndexedDB revision missed by the local
signal. Callers schedule exchanges on wakeups and on resume or reconnect.

IndexedDB reads the requested key ranges in bounded pages at one revision.
Stale transactions report a conflict. Origin storage policy, quota, eviction,
and user-cleared site data apply.

## Subscriptions and synchronization

With `sync`, `Database::sync_changes()` returns `std::io::Result<ChangeSubscription>` (`Unsupported` for an in-memory handle). This opaque type belongs to the sync API: it exposes no Tokio receiver or revision bookkeeping.

`Database::exchange_history` runs one checked session over a caller-owned
transport. It exchanges missing native changes and falls back to snapshots
when needed. It validates hashes and dependencies, applies complete batches
atomically, and reconciles generations and tombstones. Call it with opposing
roles on the two peers:

```rust,ignore
database.exchange_history(
    &mut transport, ofdb_kv::SyncRole::Initiator,
    ofdb_kv::SyncConfig::default(), || core::future::ready(Ok(())),
).await?;
```

For selected exchange, keep an independent subscription for each peer. Capture
`pending()`, map it with `Database::committed_invalidations`, and pass the
result to `exchange_history_selected`. Acknowledge the captured work only after
success. Later commits remain pending. A new subscription, a ring gap, or an
unknown change requires broad comparison.

**Local subscriptions do not observe remote-only writes.** The caller must
provide authorized remote wakeups or explicitly reconcile. Read-only commits,
failed transactions, and replayed history do not notify. Earlier complete
batches remain committed if a later batch fails.

When `server` and an embedded backend are enabled, `Database::serve_tcp` or `Database::serve_unix` hosts the database. These methods serve a shared clone of the underlying store while the `Database` remains available for explicit sync. The serving future owns the bound listener until shutdown. The caller owns the shutdown future, transport, peer selection and authorization. The caller also removes Unix socket paths after shutdown. Sync batches commit separately; interruption does not roll back earlier batches, and a later explicit session resumes reconciliation. Opening or serving does not automatically start replication.
