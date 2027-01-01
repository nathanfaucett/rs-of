# Data Node

A standalone Node stores and exchanges SQL, KV and File System Resources over Iroh. It runs without HTTP, OAuth or an issuer signing key. It currently supports direct socket addresses on Unix. The Node that Unified runs uses the same group and replication runtime.

## Add a Node

Use an administrator account in Management.

1. Open **Devices** and select **Add a device**. Management shows an invitation.
2. On the new Node, run the command that Management shows. Use a private directory on persistent storage. From a checkout:

   ```sh
   cargo run --locked -p data-node -- join .data/node '<invitation>' 'Home server'
   ```

3. Compare the public key that the command prints with the key in Management. If they are the same, select **Confirm device**. The command prints `Pairing complete`.
4. Start the Node:

   ```sh
   cargo run --locked -p data-node -- run .data/node
   ```

An invitation works once and expires. Restarting the inviting server cancels open invitations. If the command stops before it completes, create a new invitation.

The Node keeps its key, group, catalogs and replica files in the directory. Set `RUST_LOG=data_node=debug` to see why an exchange is pending. Stop with Ctrl+C. Restart with the same directory.

## What a Node gets

A Node without a Sync Rule gets every Resource. It fetches the bytes of every File System file from its peers, not only the metadata.

A Node with a Sync Rule learns the group and its changes, but gets no Resources. Sync Rules do not filter Resources yet.

The Node checks both keys locally, reconciles group history and checks membership before it exchanges Resource identities or data. After a removal, members that learn it stop exchanges with the removed Node, including an exchange in progress. A disconnected Node can still trust a removed key until it learns the removal. Removal leaves existing copies on disk.

Accounts and issuer keys do not sync to a standalone Node yet, and services cannot use a remote Node yet.

## Network settings

`network.json` in the Node directory keeps the local address and the addresses of known Nodes. An address grants no access.

```json
{
  "bind": "0.0.0.0:48101",
  "peers": {
    "<peer public key>": ["192.0.2.10:48102"]
  }
}
```

- The first start picks a UDP port and keeps it. To use a fixed port, set `bind` and restart.
- An invitation contains the direct addresses of the server that made it. There is no relay or address discovery. If the server runs in a container or behind NAT, set `bind`, publish the UDP port, and add the reachable address to `peers` on the other Node.
- A Node that joins learns only the address of the Node that invited it. Joined Nodes sync with each other through that Node. To connect two of them directly, add an address to `peers`.
- If a Node gets a new address, update `peers` on the Nodes that dial it.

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
