# of-idp-client

Generated IdP HTTP client. See [services/setup](../setup/README.md) for the integration.

## First check

Use Unix and the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p setup
```

The tests exercise setup admission with local HTTP fixtures.

See the [generated IdP contract](../../openapi/idp.json) for requests and responses.
