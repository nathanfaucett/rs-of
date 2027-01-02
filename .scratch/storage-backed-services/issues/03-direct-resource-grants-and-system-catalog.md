# 03. Support direct Resource Grants and system catalog in Storage

Status: ready-for-agent

Work status: open

Blocked by: 02

Milestone: [M3](../../../docs/goal.md#m3--server-sync-and-management)

Spec: [Storage-backed services and standard OIDC](../spec.md)

## What to build

Switch `Storage` HTTP and WebSocket authorization to the local OIDC JWKS verifier from Ticket 02. Accept User and `client_credentials` Client `sub` principals uniformly under namespace `(sub, application_id)` with `storage:read` and `storage:write` scopes.

Add direct active `ResourceGrant` creation (`GrantState::Active` or immediate grant without key-wrapping material) within an Application. Keep the 4-step wrapped-key grant flow (`Pending -> Keyed -> Ready -> Claimed`) for encrypted user vaults.

Model `storage-catalog` (SQL, KV, and File System catalogs and `ResourceGrant`s), `node-group`, and `node-pairing` as system Application Resources inside `Storage` so `Storage` and `Management` share them through standard grants.

## Acceptance checks

- [ ] A `client_credentials` service-account JWT with `storage:read` / `storage:write` creates SQL, KV, and File System Resources in its `(sub, application_id)` namespace and grants direct `ReadOnly` or `ReadWrite` access to another service-account `sub` in the same Application without key-wrapping steps.
- [ ] A User token with `storage:read` / `storage:write` uses the exact same namespace and grant checks. No `PrincipalType::User`-only gate or custom RAR `StorageAuthorizationDetail` check remains.
- [ ] Wrapped-key vault grants still enforce role limits and opaque key bounds (1 byte to 64 KiB).
- [ ] Revoking a grant or tombstoning a Resource blocks later requests and open sessions at the next access check.
- [ ] `storage-catalog`, `node-group`, and `node-pairing` are addressable as Resources under the system Application (`of:management`) and grantable to `Management`.
- [ ] `storage_server::IdpClient` live `/oauth2/introspect` calls are deleted from `Storage`.

## Scope and non-goals

- **Owns:** `services/storage-service` (`resource_grants.rs`, `database_catalog.rs`, `sql_catalog.rs`, `database_runtime.rs`, `scoped_file_system.rs`) and `services/storage-server` (`storage_authorization.rs`, `resource_access.rs`, `grants.rs`).
- **Deletions:** `services/storage-server/src/idp_client.rs` and custom RAR `StorageAuthorizationDetail` checks in `Storage`.
- **Compatibility:** Update `resource_grants` and catalog schemas in place at version 1. Reset local development data.
- **Non-goals:** Unified remote `Client` and KV WS sync protocols (Ticket 04), `ofnet` Node replication merge (Ticket 06), or removing `GET /storage/catalog/resources` (Ticket 08).

## Current evidence and qualification limits

`services/storage-server/src/router/storage_authorization.rs` calls `IdpClient::introspect` before and after operations, rejects `PrincipalType::Client`, and requires `AuthorizationDetail::Storage`. `services/storage-service/src/resource_grants.rs` requires the wrapped-key flow to reach `Claimed`.

## Comments
