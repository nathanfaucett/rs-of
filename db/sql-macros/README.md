# ofdb-sql-macros

Derive macro for SQL row decoding. See [db/sql](../sql/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-sql-macros --test from_row
```

The tests decode SQL rows through the derive macro.
