# `ofdb` — offline-first databases

`ofdb` provides two separate public facades:

- **`ofdb-sql`** (`db/sql`): relational SQL with schema catalogs, typed statements, indexes, explicit transactions, and row-level CRDT history.
- **`ofdb-kv`** (`db/kv`): typed values under UTF-8 keys with generations, tombstones, expiry, explicit transactions, and Automerge-backed history.

The public boundary is deliberately small:

- **Database** opens and controls storage, hosting, and synchronization.
- **Client** performs every query and creates explicit transactions.

Application services must use these facades, not engine- or Redb-specific crates.

## Source layout

| Area                       | Directories                                                                                   |
| -------------------------- | --------------------------------------------------------------------------------------------- |
| Public facades             | `sql`, `kv`                                                                                   |
| Shared values and platform | `value`, `platform`                                                                           |
| SQL engine and schema      | `sql-engine`, `sql-query`, `sql-schema`, `sql-translator`, `sql-history`                      |
| SQL persistence            | `sql-engine-redb`, `sql-engine-automerge`, `sql-engine-indexeddb`                             |
| KV implementation          | `kv-store`                                                                                    |
| B-tree persistence         | `btree`, `btree-redb`, `btree-automerge`, `btree-indexeddb`                                   |
| Remote query protocols     | `sql-client`, `sql-server`, `sql-proto`, `sql-protocol`, `kv-client`, `kv-server`, `kv-proto` |
| Browser bindings           | `kv-wasm` (KV), `sql-wasm` (SQL)                                                              |
| Test support               | `sql-test`, `test-fixtures`                                                                   |

The SQL and KV models are separate. They share implementation libraries where useful, not one public data interface.

`ofdb-value` owns the lossless tagged JSON codec (`encode_value` and `parse_value`, with the `serde_json` feature). The SQL browser binding and KV CLI use this codec. The SQL CLI shorthand and the KV browser plain JSON interface are separate.

## Persistence and synchronization

Native builds support in-memory and Redb persistence. Browser builds use IndexedDB. `packages/kv` and `packages/sql` build their own locked WASM crates and load separate generated modules.

Synchronization uses caller-supplied transport and authorization hooks. `ofdb` owns history validation, staging, atomic apply, batching, and cleanup. Callers own identity, Device/Resource authorization, peer discovery, transport, and remote delivery. Local commit notifications are not durable remote replay.

Detailed invariants and protocol limits live in [database design](design.md).

## Redis clients

The standalone KV server offers a loopback [Redis RESP2 subset](kv-server/README.md) for redb databases.

## Development

```bash
# Public facades
cargo test -p ofdb-sql --all-targets
cargo test -p ofdb-kv --all-targets

# Browser TypeScript packages
pnpm --filter @ofsdk/sql run build
pnpm --filter @ofsdk/kv run build
```

Use feature powersets and the repository validation policy for public behavior changes. WASM output is generated locally and is not a second source tree.

## PostgreSQL wire service

Enable the `postgres-wire` feature to serve a Redb-backed SQL Database with
`Database::serve_postgres_wire`. The server CLI can serve the same subset.

```bash
cargo run -p ofdb-sql-server-cli -- --database ./example.redb --postgres-wire 127.0.0.1:5432
psql 'host=127.0.0.1 port=5432 user=local dbname=ofdb sslmode=disable' -c 'SELECT id, title FROM entries'
```

Use the SQL facade to create and migrate the schema before serving. The live
listener opens one database. All local processes with access to the port can
read and write through this subset. Use it on a trusted host.

- Simple query protocol 3.0 with UTF-8 and one statement per message.
- `SELECT column [, column ...] FROM table` and
  `INSERT INTO table (column [, column ...]) VALUES (literal [, literal ...])`.
  Use unquoted lowercase identifiers and at most 16 columns. Insert literals
  can be single-quoted text, nonnegative integers, booleans, or NULL. The
  embedded SQL engine applies the table's normal constraints and defaults.
- Result fields use PostgreSQL text format and the TEXT type. Supported values
  are text without NUL, signed integers, booleans (`t` or `f`), and SQL NULL.
- `BEGIN`, `COMMIT`, and `ROLLBACK` use an explicit SQL facade transaction. A
  statement error aborts the block. `COMMIT` on an aborted block rolls it back.
  SQLSTATE `08007` means the facade could not confirm a commit outcome. A
  disconnect after a mutating request can also leave its outcome unknown.

Extended queries, authentication, TLS, other databases, schema changes,
migration commands, PostgreSQL catalogs, extensions, and synchronization
commands are outside this subset. Wire serving does not change the stored
format or require a data migration. Existing history and sync APIs remain
separate from PostgreSQL wire access.

The service accepts up to 16 connections. It limits frontend packets to 16 KiB,
each transaction to 4096 native read entries and 2 MiB of native reads, and each
result to 1 MiB of encoded data. Startup, request input, writes, and SQL facade
operations each have a five-second deadline. A connection closes after two
minutes. SQL facade deadlines do not guarantee interruption of in-progress
work or rollback of a commit.
