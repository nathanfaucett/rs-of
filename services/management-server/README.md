# management-server

HTTP host for role and permission administration. See [services/unified-server](../unified-server/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p management-server --test local
```

The tests check local startup and policy history.

For deployment, see the [separate composition](../../docs/deployment.md#separate-services). See [OpenAPI](../../openapi/) for HTTP contracts.

The [independent process tests](../../tests/system/README.md#ignored-independent-process-scenarios) exercise installation setup over HTTPS. Use the local check above during development.
