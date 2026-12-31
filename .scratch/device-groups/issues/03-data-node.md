# 03: Run a Node that only holds and syncs data

Status: ready-for-agent

Work status: resolved

Blocked by: 01

Spec: [One way to handle devices](../spec.md)

## What to build

An operator starts a Node process that stores SQL, KV, and File System data and syncs it with the other Nodes in its group. It needs no IdP or other service to run.

## Acceptance checks

- [x] Two Node processes in one group sync SQL, KV, and File System data and converge after both edit offline.
- [x] Each Node checks the group itself. An unknown or removed key receives no data.
- [x] The Node works with every service stopped. Restart needs only its own files.
- [x] Replication code moves out of `storage-server`. No copy stays there.
- [x] The Node has no public HTTP API and creates no signing key.

## Scope and evidence

Reuse the native replication runtime and Iroh transport. Until 05, a Node receives everything. Until 07, services can run in the same process as the Node.

## Comments

The standalone process opens an already provisioned group database. Device enrollment belongs to 04. Address hints in network.json identify dial targets only. The Node uses the native replication runtime, with a SQL group exchange before catalog discovery. Existing Unified deployments still use their service policy adapter until the Device and Selection changes.

Received metadata now wakes a content fetch, because the runtime synced File System metadata only. A file that no peer holds no longer blocks the others. Storage persistence workers now use the stack that embedded SQL needs; a Node crashed at startup without it.

Validation, on Linux loopback:

- Four process tests pass with the repository dev profile and default stacks. They cover convergence of all three stores after both Nodes edit offline, restart from local files, and an unknown and a removed Node that receive no SQL, KV or File System data.
- With the same profile, the 34 moved runtime tests and 47 `storage-service` tests pass.
- With unoptimized dependencies, `file-system` and `of-db` tests pass. The four `unified-server` tests pass with a 16 MiB test stack. Workspace Clippy passes.

Limits:

- Six `storage-server` replication and capacity tests fail with unoptimized dependencies: one WebSocket manifest test, the capacity test and four Selection replication tests. The same six fail at base `997ffd57` in the same setup. The optimized build did not finish on the 6 GB development machine, so these need a CI result.
- `just test` was not run in full.
- Removal is tested before the Nodes connect, not during a live exchange. Three or more Nodes, separate hosts and Sync Rules are not tested. Only full members sync until 05.
