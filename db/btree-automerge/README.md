# ofdb-btree-automerge

Automerge byte storage. See [db/kv-store](../kv-store/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-btree-automerge --test automerge_btree
```

The tests check document reads and writes against an in-memory byte store.
