# ofdb-kv-wasm

KV browser bindings. See [packages/kv](../../packages/kv/README.md) for the integration.

## First check

Use the repository Rust toolchain with the wasm32-unknown-unknown target. Install the pnpm workspace dependencies. Run from the repository root.

```sh
pnpm --filter @ofsdk/kv build:wasm
```

The build writes browser bindings to the consumer package. Run the consumer in a browser to check runtime behavior.

Use IndexedDB in a browser for persistence. The package build enables sync. Resource authorization belongs to Storage.
