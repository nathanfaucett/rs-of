# ofdb-sql-wasm

SQL browser bindings. See [packages/sql](../../packages/sql/README.md) for the integration.

## First check

Use the repository Rust toolchain with the wasm32-unknown-unknown target. Install the pnpm workspace dependencies. Run from the repository root.

```sh
pnpm --filter @ofsdk/sql build:wasm
```

The build writes browser bindings to the consumer package. Run the consumer in a browser to check runtime behavior.

The package build enables sync and uses the default IndexedDB backend. Use the SQL package from browser code.
