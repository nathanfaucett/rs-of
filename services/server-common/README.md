# server-common

Shared HTTP host and setup support. See [services/device-server](../device-server/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p device-server --test local
```

The test checks a service host that uses the shared server code.
