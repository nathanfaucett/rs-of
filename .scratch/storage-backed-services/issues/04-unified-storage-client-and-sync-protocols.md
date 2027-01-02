# 04. Unify Storage WS/HTTP Client and sync protocols

Status: ready-for-agent

Work status: open

Blocked by: 02, 03

Milestone: [M3](../../../docs/goal.md#m3--server-sync-and-management) and [M4](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Storage-backed services and standard OIDC](../spec.md)

## What to build

Expose one OIDC-JWT-authenticated WS/HTTP contract on `Storage` for SQL, KV, and File System Resources covering both remote `Client` operations and `Database` / `FileSystem` history sync:

1. **Remote `Client` protocol:**
   - SQL: typed statements, SQL text, interactive streaming transactions, `schema`, `row_conflicts`, `row_conflicts_batch`, `row_conflict_values`, and `resolve_row`.
   - KV: `get`, `set`, `delete`, `scan`, `scan_prefix`, `scan_all`, interactive streaming transactions, `ensure` by creation key, and `watermark`.
   - File System: `entry`, `list`, `read`, `write`, `append`, `delete`, `create_dir`, `rename`, and streaming reads.
2. **Replica `Database` / `FileSystem` WS sync protocol:**
   - SQL history sync (with pull, first upload, compare publish, check, and resolve intents).
   - KV history sync (new WS binding reusing `ofdb-kv` bounded frame exchange).
   - File System metadata and content sync.
   - Support `Authorization: Bearer <jwt>` headers for native/backend callers, plus first-frame auth and in-band token renewal before `exp` for long-lived WS sessions.

Implement the `Storage` WS/HTTP remote backend in Rust `db/sql`, `db/kv`, and `fs/file-system` using an async bearer-token provider callback.

## Acceptance checks

- [ ] Rust `ofdb_sql::Client`, `ofdb_kv::Client`, and `file_system` remote clients connect to `Storage` over WS/HTTP with an OIDC `client_credentials` token provider. They run interactive multi-statement transactions (commit and rollback on drop), inspect SQL schemas and conflicts, scan KV ranges, and stream File System reads.
- [ ] Long-lived `Client` and `Database` sync WS sessions renew expiring JWTs in-band without disconnecting. Expired or unrenewed tokens close the session with policy/unauthorized status and roll back uncommitted transactions.
- [ ] Two KV `Database` replicas sync history, generations, and tombstones through `Storage` WS sync using `storage:read` / `storage:write` scopes.
- [ ] Read-only grants and `storage:read`-only tokens permit reads and pulls, and reject writes and mutations across SQL, KV, and File System.
- [ ] Query-string `access_token` authentication is deleted from `Storage` WebSocket routes.
- [ ] `openapi/storage.json` and generated Rust/TypeScript Storage clients match the updated contract.

## Scope and non-goals

- **Owns:** `db/sql`, `db/sql-client`, `db/kv`, `db/kv-client`, `fs/file-system`, `services/storage-server` (HTTP/WS routers and sync handlers), `services/storage-api-client`, and `openapi/storage.json`.
- **Deletions:** Replace query-string `access_token` WS routes and gRPC-only backend assumptions in `db/sql-client` and `db/kv-client` in place.
- **Compatibility:** Keep all wire formats and framing at version 1 with no version numbers in names or legacy dual routes.
- **Non-goals:** TypeScript SDK wrappers (Ticket 05), `ofnet` Node replication merge (Ticket 06), or removing `services/db/src/node.rs` (Ticket 06).

## Current evidence and qualification limits

`db/sql-client` and `db/kv-client` speak Tonic gRPC without JWT auth. `fs/file-system` has no remote `Client` facade. `POST /storage/databases/{id}/sql` rejects joins, subqueries, interactive transactions, schema reads, and conflict APIs. `Storage` exposes no KV data or KV WS sync routes (`ProtocolId` supports `OfdbSql` only). File System sockets pass `access_token` in the query string without renewal.

## Comments
