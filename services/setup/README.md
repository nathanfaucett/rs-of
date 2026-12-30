# setup

Installation setup and join support. See [services/unified-server](../unified-server/README.md) for the integration.

## First check

Use Unix and the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p setup --features join --test join_admission
```

The tests check join admission over local HTTP.
