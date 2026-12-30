# ofdb-value

Shared SQL and KV values and encodings. See [db/kv-client-cli](../kv-client-cli/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-value --features serde_json --test tagged_json
```

The tests check lossless tagged JSON values.
