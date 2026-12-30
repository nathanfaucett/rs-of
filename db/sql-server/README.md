# ofdb-sql-server

SQL gRPC handlers. See [db/sql](../sql/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-sql-server --test grpc
```

The tests check SQL requests through a local gRPC server.
