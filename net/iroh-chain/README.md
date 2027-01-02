# `iroh-chain`

Reusable Iroh endpoint, pairing, allowlist, routing, mesh-message, and byte-stream crate for the `of` ecosystem.

A native Node may share one endpoint/router across service contexts. `of` persists Installation/Device trust and supplies protocol-specific authorization. `iroh-chain` does not interpret User, Application, Resource, or Sync Rule policy.

Use the repository Rust toolchain and run from the repository root. The mesh test checks byte streams in both directions. See Rustdoc for the public API. `packages/net` contains the private browser wrapper.

```bash
cargo test --locked -p iroh-chain --test mesh direct_stream_exchanges_bytes_both_ways
pnpm --filter @ofsdk/net run build
```

See [networking and synchronization](../../docs/architecture.md#networking-and-synchronization) for ownership boundaries. Endpoint pairing and allowlisting must not be used as substitutes for group membership or Resource authorization.
