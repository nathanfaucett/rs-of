# ofdb-btree

Ordered byte stores and their interfaces. See [db/kv-store](../kv-store/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-kv-store --test backends
```

The tests exercise byte-store operations through the KV store.
