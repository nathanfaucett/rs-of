# 03: Run a Node that only holds and syncs data

Status: ready-for-agent

Work status: open

Blocked by: 01

Spec: [One way to handle devices](../spec.md)

## What to build

An operator starts a Node process that stores SQL, KV, and File System data and syncs it with the other Nodes in its group. It needs no IdP or other service to run.

## Acceptance checks

- [ ] Two Node processes in one group sync SQL, KV, and File System data and converge after both edit offline.
- [ ] Each Node checks the group itself. An unknown or removed key receives no data.
- [ ] The Node works with every service stopped. Restart needs only its own files.
- [ ] Replication code moves out of `storage-server`. No copy stays there.
- [ ] The Node has no public HTTP API and creates no signing key.

## Scope and evidence

Reuse the native replication runtime and Iroh transport. Until 05, a Node receives everything. Until 07, services can run in the same process as the Node.

## Comments
