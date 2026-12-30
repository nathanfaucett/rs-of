# ofdb-sql-engine-redb

Native redb SQL engine adapter. See [db/sql](../sql/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-sql --features sql,redb --test existing
```

The test opens an existing redb database and checks rejection of missing or corrupt files.

Use the SQL facade with its redb feature on native targets.
