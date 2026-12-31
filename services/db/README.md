# of-db

Shared SQL adapters and schema support. See [services/idp-service](../idp-service/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p of-db --test adapter_schema
```

The tests check schema behavior through the service database adapter.
