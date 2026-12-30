# file-system-wasm

Filesystem browser bindings. See [packages/file-system](../../packages/file-system/README.md) for the integration.

## First check

Use the repository Rust toolchain with the wasm32-unknown-unknown target. Install the pnpm workspace dependencies. Run from the repository root.

```sh
pnpm --filter @ofsdk/file-system build:wasm
```

The build writes browser bindings to the consumer package. Run the consumer in a browser to check runtime behavior.

The package build enables the browser feature. File operations use the browser persistence APIs.
