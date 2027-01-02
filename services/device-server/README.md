# device-server

HTTP API to list, invite, confirm, rename and remove the Nodes of an Installation, and to set their Sync Rules. It changes the group on the Node that it uses. Other Nodes learn the change by sync. See [services/unified-server](../unified-server/README.md) for the integration.

## First check

Use the repository Rust toolchain. Run from the repository root.

```sh
cargo test --locked -p device-server --test local
```

The test starts the local Device runtime with its Node.

With `node` in its configuration, `device-server` uses a [Node in another process](../data-node/README.md#accept-services) and asks Management for permission decisions. Without it, `device-server` runs its own Node in `<data_dir>/node`. The [data Node guide](../data-node/README.md#add-a-node) shows how to add another Node and which network settings it needs. The [Device API tests](../data-node/tests/device_service/main.rs) join real Nodes through this API.

For deployment, see the [separate composition](../../docs/deployment.md#separate-services). See [OpenAPI](../../openapi/) for HTTP contracts.

The [independent process tests](../../tests/system/README.md#ignored-independent-process-scenarios) exercise installation setup over HTTPS. Use the local check above during development.
