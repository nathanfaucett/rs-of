# of-device-client

Generated Device HTTP client. See [services/data-node](../data-node/README.md) for the integration.

## First check

Use Unix and the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p data-node --lib device_client
```

The tests read the Device list from a local HTTP fixture.

See the [generated Device contract](../../openapi/device.json) for requests and responses.
