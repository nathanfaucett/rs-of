# ofdb-kv-client

KV gRPC client implementation. See [db/kv](../kv/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-kv --features remote,in-memory,server --test remote_facade_transaction -- --ignored
```

The loopback test checks commit and rollback through the remote facade.
