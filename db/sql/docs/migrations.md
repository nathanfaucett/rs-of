# Explicit application migrations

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
there is no migration lock or automatic conflict retry. A stale revision reports
`ErrorKind::Conflict`. Errors remain structured query errors, not classifications inferred from message text.

After an error, do not execute the failed SQL directly or remove history. When
ready to try again, explicitly call `client.migrate(&migrations).await` with the
same complete list. The new decision transaction checks committed history and
skips completed transformations, including a commit whose response was lost.
Inspect `current_version` and `applied_versions` on success. A failed invocation
returns an error, not a partial result; it can still have earlier committed
versions. A later successful result lists only that later call's applied versions.

A pre-commit error has `commit_outcome_unknown() == false`. This does not undo
earlier successful versions. Once commit is attempted, any error except
`Conflict`, including a deadline, has an unknown outcome at this API boundary. A
conflict proves that the version was not applied. A timeout does
not cancel remote work or prove rollback. Uncommitted handles are rolled back or
dropped; a remote server cleans up when it observes stream closure. An issued
IndexedDB commit remains observed independently of the waiting caller.

Only existing engine SQL is supported. `ALTER TABLE` supports `ADD COLUMN`, not
rename, drop-column, type changes, or automatic table rebuilds. There are no
callbacks, down migrations, automatic opening upgrades, or physical storage-format
upgrades. Replication and sync policy are outside this operation.
