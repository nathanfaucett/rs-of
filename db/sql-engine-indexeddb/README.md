# ofdb-sql-engine-indexeddb

IndexedDB SQL engine adapter. See [db/sql](../sql/README.md) for the integration.

## First check

Use the repository Rust toolchain with the wasm32-unknown-unknown target. Install the pnpm workspace dependencies. Run from the repository root.

```sh
pnpm --filter @ofsdk/sql build:wasm
```

The build writes browser bindings to the consumer package. Run the consumer in a browser to check runtime behavior.

Use the [SQL facade](../sql/README.md) with its IndexedDB feature. This adapter builds for wasm32-unknown-unknown.
