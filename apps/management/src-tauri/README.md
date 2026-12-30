# lidp

Management desktop host and local owner setup. See the [native setup handoff](NATIVE-SETUP.md).

## Build blocker

The root Cargo workspace omits this host. The command below reproduces the manifest error from the repository root.

```sh
cargo test --manifest-path apps/management/src-tauri/Cargo.toml --lib
```

Host tests also require the repository Rust toolchain, the Linux Tauri system libraries, and a built Management frontend.
