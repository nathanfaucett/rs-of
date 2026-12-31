# key

Key and credential-store support. See [services/idp-service](../idp-service/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p key --test master_key
```

The tests check the key API with test data.
