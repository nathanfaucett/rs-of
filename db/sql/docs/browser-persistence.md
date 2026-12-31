# Browser SQL persistence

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
commits check the revision again before writing. SQL reports a conflict as
`ErrorKind::Conflict`, which proves that nothing was applied, and other storage and
commit failures as `ErrorKind::Storage`. A statement outside an explicit transaction
starts again after a conflict, at most 16 times. Rollback and drop discard staging.
A failed SQL statement aborts its explicit transaction. Commit success means
native IndexedDB completion. The adapter continues observing an issued commit
if the caller stops waiting.

Transaction setup reads metadata. Point reads fetch one record and range reads
fetch up to 128 records per page. Broad queries and retained history can still
require substantial I/O and memory. Names are origin-scoped. Private-mode
restrictions, quota, eviction and user-cleared site data apply. See the
[byte adapter](../../btree-indexeddb/README.md) for format and lifecycle details.

Window and Dedicated Worker builds do not require a Tokio runtime, native
networking, or Redb. Consumers must provision an adequate Wasm stack; the historical
test harness used 16 MiB. No default-stack guarantee is claimed.

## Browser checked synchronization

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
