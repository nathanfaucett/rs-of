# Offline-first databases

Use the [SQL facade](sql/README.md) for relational data or the [KV facade](kv/README.md) for values under UTF-8 keys. The Database opens storage and coordinates sync. Its Client runs queries and transactions.

Run a focused check from the repository root with the project Rust toolchain:

```sh
cargo test --locked -p ofdb-sql -p ofdb-kv --features ofdb-sql/in-memory,ofdb-sql/sql,ofdb-kv/in-memory
```

The tests use disposable data. For browser use, see the [SQL](../packages/sql/README.md) and [KV](../packages/kv/README.md) packages.

- [Database design](design.md) covers storage, reconciliation, and protocol limits.
- [Persistence synchronization](../docs/persistence-sync.md) explains where transport and authorization fit.
- [KV server](kv-server/README.md) documents the Redis RESP2 subset.
- [PostgreSQL wire service](postgres-wire.md) documents the SQL subset and listener limits.
