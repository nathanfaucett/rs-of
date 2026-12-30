# ios-autofill

Rust static library for the iOS AutoFill extension. See [apps/password-manager](../../README.md) for the integration.

## First check

Use the repository Rust toolchain. Building or running the extension requires macOS and Xcode. The command tests only the Rust library. Run from the repository root.

```sh
cargo test --locked --manifest-path apps/password-manager/src-tauri/ios/Cargo.toml
```

The host test calls the Rust library boundary with the disposable vault fixture.
