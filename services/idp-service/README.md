# idp-service

Identity, credentials and OAuth authority. See [services/idp-server](../idp-server/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p idp-service --features ofdb,local-private-keys --test local_private_keys
```

The tests check the local private-key repository with disposable data.

See the [idp glossary](GLOSSARY.md) for the service terms.

See the [IdP design](docs/design.md) and [local security rules](docs/local-security.md).
