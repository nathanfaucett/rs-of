# Data Node

A standalone Node stores and exchanges SQL, KV and File System Resources over Iroh. It runs without HTTP, OAuth or an issuer signing key. It currently supports full members and direct socket addresses on Unix. Unified still uses its existing Device and Selection policy with the same native replication runtime.

## Start a provisioned Node

Run these commands from the repository root. Use a private directory on persistent storage.

```sh
cargo run --locked -p data-node -- identity .data/node
```

The command prints the public key. Keep the private `device.key` on this Node. Provision `group.redb` with the approved Device Group SQL history, including this public key and its peers. The standalone binary does not grant membership or create a group. The [process test](tests/process.rs) shows how to prepare a test group with the shared Rust protocol. There is no service enrollment workflow for this binary yet.

Save `network.json` in the same directory. Replace the placeholder with the other Node's public key and configure both ends with each other's address.

```json
{
  "bind": "127.0.0.1:48101",
  "peers": {
    "<peer public key>": "127.0.0.1:48102"
  }
}
```

```sh
cargo run --locked -p data-node -- run .data/node
```

Set `RUST_LOG=data_node=debug` to see why an exchange is pending. Stop with Ctrl+C. Restart with the same directory. The Node retains its group, database and filesystem catalogs and replica files. It fetches the bytes of every File System file from its peers, not only the metadata. A peer address grants no access. The Node checks both keys locally, reconciles group history and checks membership before exchanging Resource identities or data. Learning a removal stops that peer's exchanges. A disconnected Node can still trust a removed key until it learns the removal. Removal leaves existing copies on disk.

This is a new development data layout. Start with an empty directory. There is no migration from a Unified installation. Account and issuer key replication and remote service access are separate work.
