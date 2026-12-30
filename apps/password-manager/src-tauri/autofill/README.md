# autofill

Shared native AutoFill provider. See [apps/password-manager/src-tauri](../README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked --manifest-path apps/password-manager/src-tauri/autofill/Cargo.toml
```

The provider tests use a disposable vault fixture to check lookup and matching.
