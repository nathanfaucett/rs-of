# 06. Merge data-node replication and pairing into Storage

Status: ready-for-agent

Work status: open

Blocked by: 01, 03, 04

Milestone: [M4](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Storage-backed services and standard OIDC](../spec.md)

## What to build

Merge `services/data-node` into `Storage` (`services/storage-service` and `services/storage-server`). `Storage` holds local Resource replicas, serves OIDC-protected HTTP/WS, and runs `ofnet` (Iroh) Node-to-Node replication in one binary.

- Replicate `node-group` across all member Nodes.
- Replicate all other system Application Resources and all user Application Resources across full Nodes (no Sync Rule).
- Restrict limited Nodes (with a Sync Rule) to `node-group` and matching `(User, Application)` Resources. Release excluded copies only after a full Node confirms a copy.
- Drive live Iroh UDP pairing invitations, incoming offers, and confirmations reactively through the shared `node-pairing` and `node-group` Resources via `sync_changes()`.
- Rely on declarative `ofdb-sql` conflict settlement (Ticket 01) automatically on history apply, with no `idp-service` or `management-service` callbacks in `Storage`.

## Acceptance checks

- [ ] Two standalone `Storage` Nodes pair from an invitation written to `node-pairing`, replicate `node-group`, and converge SQL, KV, and File System Resources (including system Application Resources on full Nodes) over `ofnet` across offline edits and restarts.
- [ ] A limited Node with a Sync Rule never receives system Application Resources other than `node-group` or out-of-rule user Resources. Narrowing a full Node stops disallowed sync immediately and deletes excluded copies only after full-Node confirmation.
- [ ] Removing a Node stops replication when learned and keeps remaining Nodes running.
- [ ] `services/data-node` `services.json` mTLS gRPC server, leaf-certificate pinning, `Store` enum, `AccountStores`, `Resources` gRPC proxy, `Group` gRPC proxy, `services/db/src/node.rs`, and `data-node` dependencies on `idp-service` and `management-service` are deleted.
- [ ] `Storage` CLI supports Node `identity`, `join`, `status`, and `serve`.

## Scope and non-goals

- **Owns:** `services/storage-service`, `services/storage-server`, `services/db`, and deletion of `services/data-node` after moving `ofnet` replication and pairing modules into `Storage`.
- **Compatibility:** Replace `data-node` storage layouts and CLI directly at version 1. Do not keep `services.json` or mTLS gRPC proxy paths.
- **Non-goals:** `Management` HTTP routes for Devices and Nodes (Ticket 08), or `docker-compose.separate.yml` cutover (Ticket 09).

## Current evidence and qualification limits

`services/data-node` currently runs a separate process with `services.json` mTLS gRPC (`src/services/listener.rs`), `AccountStores` (`src/account_stores.rs`), `resources.proto` gRPC proxies, and direct imports of `idp_service::ofdb::settle` and `management_service::ofdb::settle`.

## Comments
