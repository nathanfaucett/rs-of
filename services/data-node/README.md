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

An administrator can limit a Node with a Sync Rule, when adding it or later. The rule names Applications, Users, or both. An empty list does not limit. If the rule names both, a Resource must match both. A User in a rule is the owner of the Resource, so a Resource Grant does not change what a Node gets.

- Both Nodes check the rules of both before they send or apply data. A Node learns no identifier of a Resource outside its rule from the other Nodes.
- A rule change stops exchanges that are no longer allowed, including one in progress. The Node that the administrator uses applies it at once. Other Nodes apply it when they learn of it.
- A Node with a rule learns the group, but never sends group changes, and other Nodes refuse them.
- After a rule becomes narrower, the Node keeps the data that it already has.
- Two Nodes that both have a rule do not sync with each other. Each needs a Node without a rule.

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

This is a development data layout. Start with an empty directory. There is no migration from an earlier layout.
