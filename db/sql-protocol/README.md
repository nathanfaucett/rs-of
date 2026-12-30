# ofdb-sql-protocol

Conversions between SQL types and gRPC messages. See [db/sql-client](../sql-client/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-sql --features remote,sql,redb,in-memory,server --test remote
```

The loopback SQL tests exercise conversions in the request and response path.
