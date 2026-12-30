# ofdb-btree-redb

Native redb byte storage. See [db/sql-engine-redb](../sql-engine-redb/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-btree-redb --test changes
```

The tests check when committed changes become visible.
