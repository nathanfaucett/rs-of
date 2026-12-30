# ofdb-sql-proto

Generated SQL gRPC messages and bindings. See [db/sql-protocol](../sql-protocol/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-sql-proto --test wire_fixtures
```

The tests check SQL wire fixtures.
