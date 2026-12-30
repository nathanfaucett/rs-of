# ofdb-sql-client

SQL gRPC client implementation. See [db/sql](../sql/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-sql --features remote,sql,redb,in-memory,server --test remote
```

The tests open a loopback SQL connection and execute queries through the facade.
