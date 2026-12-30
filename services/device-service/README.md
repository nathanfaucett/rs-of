# device-service

Device records, approval and revocation. See [services/device-server](../device-server/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p device-service --features ofdb --test device_contract
```

The tests check Device contract behavior.

See the [device glossary](GLOSSARY.md) for the service terms.
