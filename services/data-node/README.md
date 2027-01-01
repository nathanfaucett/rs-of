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

This is a new development data layout. Account and issuer key replication between Nodes is separate work.

## Accept services

A Node can hold the data of the IdP, Management and Storage of one Installation. These services then need no data directory. Save `services.json` in the Node directory:

```json
{
  "bind": "0.0.0.0:7443",
  "certificate": "/etc/of/node.pem",
  "private_key": "/etc/of/node.key",
  "client_ca": "/etc/of/ca.pem",
  "services": {
    "idp": "/etc/of/idp.pem",
    "management": "/etc/of/management.pem",
    "storage": "/etc/of/storage.pem"
  }
}
```

The connection always uses mutual TLS. Each entry pins the exact certificate of one service. The Node refuses every other certificate, including one from the same CA. Without this file the Node accepts no services. A Node key from the Device Group gives no access to a service store, and a service certificate gives no access to Node sync.

| Service    | Stores on the Node                                                  |
| ---------- | ------------------------------------------------------------------- |
| IdP        | `services/identity.redb` and encrypted `services/signing-keys.redb` |
| Management | `services/policy.redb`                                              |
| Storage    | Resource catalogs, Resource Grants, and the Resources               |

In the configuration of each service, set `node`:

```yaml
node:
  endpoint: https://node.example.com:7443
  ca_certificate: /etc/of/ca.pem
  client_certificate: /etc/of/idp.pem
  client_key: /etc/of/idp.key
```

The IdP also needs `signing_secret`, the path of its deployment secret, and `management_permissions`, because Management owns the policy. Never put the secret on the Node.

A service with `node` never runs the setup ceremony. Set up the Installation without a Node first. Then stop the services and the Node and copy these files:

| From                                   | To in the Node directory     |
| -------------------------------------- | ---------------------------- |
| IdP `idp.redb`                         | `services/identity.redb`     |
| IdP `idp.redb`                         | `services/policy.redb`       |
| IdP `idp-keys.redb` (keep mode `0600`) | `services/signing-keys.redb` |

To use another Node with the same data, change `endpoint` and restart the services. Do not run two Nodes on copies of the same data.

Storage checks the User and the Resource Grant for each request and during each sync. The Node runs the sync itself and checks that the service allowed the read or write. The [cross-process test](../../tests/services_on_a_node.rs) covers these paths.
