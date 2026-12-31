# lidp

Management desktop host and local owner setup. See the [native setup handoff](NATIVE-SETUP.md).

This crate is its own Cargo workspace, so root `--workspace` commands do not include it. `just test` runs its tests.

## First check

Use the repository Rust toolchain. On Linux, install the Tauri system libraries. Run from the repository root.

```sh
cargo test --manifest-path apps/management/src-tauri/Cargo.toml --target-dir target --lib
```

The tests use temporary roots. They start a local HTTPS host, close it, reset it, and check that retained state survives. They do not open a window or change operating system trust.
