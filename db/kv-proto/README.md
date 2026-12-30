# ofdb-kv-proto

Generated KV gRPC messages and bindings. See [db/kv-client](../kv-client/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p ofdb-kv --features remote,in-memory,server --test remote_facade_transaction -- --ignored
```

The loopback transaction checks that the KV client and server agree on the wire messages.
