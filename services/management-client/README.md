# of-management-client

Generated Management HTTP client. See [services/idp-server](../idp-server/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p idp-server --lib permission_evaluation_tests
```

The tests exercise the IdP permission evaluator, including requests through the Management client.

See the [generated Management contract](../../openapi/management.json) for requests and responses.
