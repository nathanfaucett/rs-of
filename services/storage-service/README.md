# storage-service

Resource catalogs, access and placement policy. See [services/storage-server](../storage-server/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p storage-server --features network --test local
```

The test starts a local Storage runtime with shared and separate owner databases.

See the [storage glossary](GLOSSARY.md) for the service terms.

See the [API behavior](docs/api.md) and [sync boundaries](docs/sync-architecture.md).
