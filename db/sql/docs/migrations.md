# Explicit application migrations

With `sql`, embedded and remote Query Handles use the same Rust runner:

```rust,ignore
use ofdb_sql::Migration;

let migrations = [
    Migration::new(1, "create entries", "CREATE TABLE entries (id UUID PRIMARY KEY, text TEXT)"),
    Migration::new(2, "add label", "ALTER TABLE entries ADD COLUMN label TEXT DEFAULT 'untitled'"),
];
let result = client.migrate(&migrations).await?;
assert_eq!(result.current_version, 2);
// result.applied_versions contains only versions committed by this call.
```

Call this before queries that need the new schema. `Database` construction and
open never run migrations. Supply the complete list each time, in ascending
version order, with unique strictly increasing `u32` versions and nonempty SQL
batches. Applied SQL is immutable:
SHA-256 fingerprints cover the exact UTF-8 text, including whitespace.
The complete list is translated before any mutation. Empty, comment-only, and
semicolon-only batches, invalid SQL, duplicate versions, gaps, and out-of-order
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

Each pending migration commits its schema changes, data changes, and completion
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
