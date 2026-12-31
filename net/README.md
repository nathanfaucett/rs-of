# Endpoint and mesh networking

Use [iroh-chain](iroh-chain/README.md) for native Iroh endpoints, pairing, mesh messages, and ordered streams. For browsers, use [the TypeScript wrapper](../packages/net/README.md) over [WASM](iroh-chain-wasm/README.md).

With the project Rust toolchain, run from the repository root:

```sh
cargo test --locked -p iroh-chain --all-targets
```

The tests exercise local endpoints. See [networking terms](../GLOSSARY.md#endpoint-mesh-ofnet) and [synchronization ownership](../docs/architecture.md#networking-and-synchronization). Device approval and Resource authorization belong to the service owners.
