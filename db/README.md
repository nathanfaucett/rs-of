# `ofdb` — offline-first databases

`ofdb` provides two separate public facades:

- **`ofdb-sql`** (`db/sql`): relational SQL with schema catalogs, typed statements, indexes, explicit transactions, and row-level CRDT history.
- **`ofdb-kv`** (`db/kv`): typed values under UTF-8 keys with generations, tombstones, expiry, explicit transactions, and Automerge-backed history.

The public boundary is deliberately small:

- **Database** opens and controls storage, hosting, and synchronization.
- **Client** performs every query and creates explicit transactions.

Application services must use these facades, not engine- or Redb-specific crates.

## Source layout

| Area | Directories |
| --- | --- |
| Public facades | `sql`, `kv` |
| Shared values and platform | `value`, `platform` |
| SQL engine and schema | `sql-engine`, `sql-query`, `sql-schema`, `sql-translator`, `sql-history` |
| SQL persistence | `sql-engine-redb`, `sql-engine-automerge`, `sql-engine-indexeddb` |
| KV implementation | `kv-store` |
| B-tree persistence | `btree`, `btree-redb`, `btree-automerge`, `btree-indexeddb` |
| Remote query protocols | `sql-client`, `sql-server`, `sql-proto`, `sql-protocol`, `kv-client`, `kv-server`, `kv-proto` |
| Browser bindings | `kv-wasm` (KV), `sql-wasm` (SQL) |
| Test support | `sql-test`, `test-fixtures` |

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
