# ofdb-sql-engine

Embedded SQL execution interfaces. See [db/sql](../sql/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo run --locked -p ofdb-sql --features sql,in-memory --example in_memory
```

The example exits successfully.
