# ofdb-platform

Platform-dependent future and thread-safety types. See [fs/file-system](../../fs/file-system/README.md) for the consumer.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p file-system --test public_api
```

The compile-fail tests check the public filesystem boundary.
