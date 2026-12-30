# ofdb-sql-engine-automerge

Automerge SQL engine implementation. See [db/sql](../sql/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-sql-engine-automerge --test catalog_snapshot
```

The tests check the catalog snapshots the SQL engine reads from Automerge.
