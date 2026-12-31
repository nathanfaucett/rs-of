# signaling-service

Transient Room state and message routing. See [services/signaling-server](../signaling-server/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p signaling-server --test process
```

The tests start a local process and check WebSocket behavior.
