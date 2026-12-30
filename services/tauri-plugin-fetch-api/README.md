# tauri-plugin-fetch-api

Native HTTP bridge for Tauri. The [guest bindings](guest-js/index.ts) use the plugin commands to stream requests and responses.

## First check

Use the repository Rust toolchain. Install the native Tauri system libraries. Run from the repository root.

```sh
cargo check --locked -p tauri-plugin-fetch-api
```

Cargo checks the Rust interface.

A host integrates the bridge through its public `init` function and supplies the request handler. The current app manifests do not register this plugin.
