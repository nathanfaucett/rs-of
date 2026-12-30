# of-storage-api-client

Generated Storage HTTP client. The root package lists this crate as a development dependency.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked --test owner_boundaries authorized_whole_filesystem_residency_uses_public_storage_owner
```

The test calls the Storage API through the generated client and checks the reported Residency.

See the [generated Storage contract](../../openapi/storage.json) for requests and responses.
