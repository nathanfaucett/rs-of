# password-manager

Password Manager native host. See [apps/password-manager](../README.md) for the integration.

## First check

Use the repository Rust toolchain. Install the Linux Tauri system libraries. Run from the repository root.

```sh
cargo check --locked --manifest-path apps/password-manager/src-tauri/Cargo.toml
```

Cargo checks the native host. Prepare the frontend and start the window as described in the app guide.
