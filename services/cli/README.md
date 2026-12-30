# cli

Shared command-line support. See [services/idp-server](../idp-server/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo run --locked -p idp-server --bin idp-server -- --help
```

The command prints host options and exits.
