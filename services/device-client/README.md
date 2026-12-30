# of-device-client

Generated Device HTTP client. See [services/setup](../setup/README.md) for the integration.

## First check

Use Unix and the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p setup --features join --test join_admission
```

The tests exercise the joining Node's Device admission path.

See the [generated Device contract](../../openapi/device.json) for requests and responses.
