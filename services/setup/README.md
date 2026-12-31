# setup

Installation setup support. See [services/unified-server](../unified-server/README.md) for the integration.

## First check

Use Unix and the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p setup
```

The tests check setup admission over local HTTP.
