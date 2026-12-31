# ofdb-kv-server-cli

Standalone KV host. See [db/kv](../kv/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo run --locked -p ofdb-kv-server-cli -- --help
```

The command prints host options and exits.

Use the [KV server guide](../kv-server/README.md) to start a disposable Redis-compatible server. The Redis protocol supports only the commands listed there.
