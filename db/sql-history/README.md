# ofdb-sql-history

SQL history staging and reconciliation. See [db/sql](../sql/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-sql-history --features shared-stage --test shared_stage
```

The tests check that SQL staging stores ordered records in the shared host.
