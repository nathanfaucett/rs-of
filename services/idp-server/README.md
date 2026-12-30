# idp-server

HTTP host for OAuth and OIDC. See [services/unified-server](../unified-server/README.md) for the integration.

## First check

Use Linux and the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p idp-server --test node_provisioning_inheritance
```

The tests check Node provisioning on Linux.

For deployment, see the [separate composition](../../docs/deployment.md#separate-services). See [OpenAPI](../../openapi/) for HTTP contracts.

The [independent process tests](../../tests/system/README.md#ignored-independent-process-scenarios) exercise installation setup over HTTPS. Use the local check above during development.
