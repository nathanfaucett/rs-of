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

The Node keeps its key, group, catalogs and replica files in the directory. Set `RUST_LOG=data_node=debug` to see why an exchange is pending. Stop with Ctrl+C or SIGTERM. Restart with the same directory.

## What a Node gets

A Node without a Sync Rule gets every Resource. It fetches the bytes of every File System file from its peers, not only the metadata.

An administrator can limit a Node with a Sync Rule, when adding it or later. The rule names Applications, Users, or both. An empty list does not limit. If the rule names both, a Resource must match both. A User in a rule is the owner of the Resource, so a Resource Grant does not change what a Node gets.

- Both Nodes check the rules of both before they send or apply data. A Node learns no identifier of a Resource outside its rule from the other Nodes.
- A rule change stops exchanges that are no longer allowed, including one in progress. The Node that the administrator uses applies it at once. Other Nodes apply it when they learn of it.
- A Node with a rule learns the group, but never sends group changes, and other Nodes refuse them.
- After a rule becomes narrower, the Node deletes its copies outside the rule. This is local: other Nodes keep the Resource, and no Tombstone is made. If the rule becomes wider, the Resource syncs back.
- Two Nodes that both have a rule do not sync with each other. Each needs a Node without a rule.

### How a Node frees a copy

1. The limited Node shows a connected full Node its exact history of one Resource. The claim names the group revision, which binds the answer to the current rules and members.
2. The full Node confirms only if its own copy contains all of this history. For a File System it also reads every current file again and checks its digest. A Passthrough copy or a missing file does not confirm. If the Resource is deleted on the limited Node, the full Node must know the Tombstone.
3. The limited Node blocks writes to its copy, and compares the history and the group revision again. If one of them changed, the copy stays. If not, it records the decision on disk.
4. It deletes the copy and forgets the Resource. A deleted Resource keeps its Tombstone.

A Node that stops before the decision is on disk still has a complete copy, and starts again. A Node that stops later completes the deletion at the next start and does not need another Node.

Without a confirmation the copy stays, and **Devices** shows a warning for that Node. The Node tries again when the group changes and at least every 30 seconds. Data that did not sync before the rule became narrower cannot sync while the rule excludes it. Make the rule wider until the data syncs, then set it again.

The name of a database or KV store does not sync yet. A copy whose name the full Node does not know stays. Resource Grants on the Node stay.

The Node checks both keys locally, reconciles group history and checks membership before it exchanges Resource identities or data. After a removal, members that learn it stop exchanges with the removed Node, including an exchange in progress. A disconnected Node can still trust a removed key until it learns the removal. Removal leaves existing copies on disk.

### Accounts and keys on Nodes

Nodes without a Sync Rule also sync the accounts, the policy and the encrypted issuer keys of the Installation, in both directions. This needs no service and no setting. A Node with a rule gets none of them. When a Node gets a rule, it frees these stores in the same way as a Resource. If it accepts services at that time, it stops with an error and frees them after the next start.

Choose a Node without a rule only if you trust it with all accounts. It holds password hashes and can change accounts and permissions. It cannot read the issuer keys. See [the IdP security rules](../idp-service/docs/local-security.md#sync-between-nodes).

**Devices** shows for each full Node whether its accounts and keys are up to date. Management does not run when its Node failed. Then run this command on the other Node. It reads the last comparison from `services/sync.json`:

```sh
cargo run --locked -p data-node -- status .data/node
```

A removed Node keeps everything that it had, including accounts and encrypted keys. The removal signs nobody out.

If an Installation keeps its accounts in the data directories of the services, its Nodes do not get them. Move the services to a Node first.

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

## Accept services

A Node can hold the data of the IdP, Management, Device and Storage of one Installation. These services then need no data directory. Save `services.json` in the Node directory:

```json
{
  "bind": "0.0.0.0:7443",
  "certificate": "/etc/of/node.pem",
  "private_key": "/etc/of/node.key",
  "client_ca": "/etc/of/ca.pem",
  "services": {
    "idp": "/etc/of/idp.pem",
    "management": "/etc/of/management.pem",
    "device": "/etc/of/device.pem",
    "storage": "/etc/of/storage.pem"
  }
}
```

The connection always uses mutual TLS. Each entry pins the exact certificate of one service. The Node refuses every other certificate, including one from the same CA. Without this file the Node accepts no services. A Node with this file starts a Node group if it has none. A Node key from the Device Group gives no access to a service store, and a service certificate gives no access to Node sync.

| Service    | Stores on the Node                                                  |
| ---------- | ------------------------------------------------------------------- |
| IdP        | `services/identity.redb` and encrypted `services/signing-keys.redb` |
| Management | `services/policy.redb`                                              |
| Device     | The Node group and its Sync Rules                                   |
| Storage    | Resource catalogs, Resource Grants, and the Resources               |

In the configuration of each service, set `node`:

```yaml
node:
  endpoint: https://node.example.com:7443
  ca_certificate: /etc/of/ca.pem
  client_certificate: /etc/of/idp.pem
  client_key: /etc/of/idp.key
```

The IdP also needs `signing_secret`, the path of its deployment secret. Never put the secret on the Node. The IdP and Device need `management_permissions`, because Management owns the policy. Each uses its own Client, and Management lists both in `idp_permission_evaluator_client_id` and `device_permission_evaluator_client_id`.

A service with `node` never runs the setup ceremony. Set up the Installation without a Node first. Then stop the services and the Node. To keep the Node group, use the `node` directory of the Device data directory as the Node directory. Copy these files into it:

| From                                   | To in the Node directory     |
| -------------------------------------- | ---------------------------- |
| IdP `idp.redb`                         | `services/identity.redb`     |
| IdP `idp.redb`                         | `services/policy.redb`       |
| IdP `idp-keys.redb` (keep mode `0600`) | `services/signing-keys.redb` |

The tests do not cover a move of existing Resources from a Storage data directory.

### Move the services to another Node

Use this after the Node of the services failed, or to replace it. The other Node must have no rule.

1. Before a planned move, check on **Devices** that the accounts and keys of the other Node are up to date. After a failure, run `data-node status` on the other Node. Changes that the failed Node did not send are lost, for example a key rotation or a revoked login.
2. Stop the services, and make sure that the failed Node does not serve them again.
3. Save `services.json` on the other Node and restart it. The Node refuses the services until it received all accounts once.
4. On the host of the services, set `endpoint` to the other Node. If this is a new host, bring `idp-signing.secret` and the other secrets of the services from your backup. No Node has the signing secret, and without it the IdP does not start.
5. Start the services. Passwords, open logins and tokens continue to work.
6. Remove the failed Node on **Devices**.

Do not run two Nodes on file copies of the same data.

Storage checks the User and the Resource Grant for each request and during each sync. The Node runs the sync itself and checks that the service allowed the read or write. The [cross-process test](../../tests/services_on_a_node.rs) covers these paths.
