# iroh-chain-wasm

Iroh chain browser bindings. See [packages/net](../../packages/net/README.md) for the integration.

## First check

Use the repository Rust toolchain with the wasm32-unknown-unknown target. Install the pnpm workspace dependencies. Run from the repository root.

```sh
pnpm --filter @ofsdk/net build:wasm
```

The build writes browser bindings to the consumer package. Run the consumer in a browser to check runtime behavior.

The wrapper enables the web feature of iroh-chain. The transport carries bytes. Storage owns Resource authorization.
