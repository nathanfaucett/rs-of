# 05. Update frontend SDK and apps for unified OIDC Storage

Status: ready-for-agent

Work status: open

Blocked by: 02, 04

Milestone: [M3](../../../docs/goal.md#m3--server-sync-and-management) and [M4](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Storage-backed services and standard OIDC](../spec.md)

## What to build

Update the TypeScript client and SDK packages to use standard OIDC `ES256` tokens, `storage:read` / `storage:write` scopes, and the unified `Storage` WS/HTTP `Client` and `Database` sync protocols from Ticket 04.

- Remove RAR `authorization_details` token requests and query-string `access_token` WebSocket URLs.
- Add in-band WebSocket JWT renewal before `exp`.
- Add `sdk.attachKvDatabase` for signed-in KV replica sync alongside `attachSqlDatabase` and `attachFileSystem`.
- Expose remote `Client` handles on `@ofsdk/storage-client` / `@ofsdk/sdk` so web and custom apps can query SQL, KV, and File System Resources without local replicas.
- Update `apps/password-manager` and `apps/logger` to the updated SDK interfaces.

## Acceptance checks

- [ ] Browser OIDC sign-in and token renewal acquire standard `ES256` JWTs with `storage:read` / `storage:write` scopes (no `authorization_details`).
- [ ] `@ofsdk/sdk` syncs SQL, KV (`attachKvDatabase`), and File System replicas over `Storage` WebSockets with first-frame auth and in-band token renewal. No WebSocket URL contains `access_token`.
- [ ] `@ofsdk/storage-client` and `@ofsdk/sdk` expose remote SQL, KV, and File System `Client` operations usable by custom apps without local replicas.
- [ ] Package tests and Chromium acceptance suites pass for `@ofsdk/sdk`, `apps/password-manager` (vault link, restore, shared vault), and `apps/logger` (records and >100 MiB photo corpus).

## Scope and non-goals

- **Owns:** `packages/oidc-client`, `packages/storage-client`, `packages/storage-sync-client`, `packages/storage-db-collection`, `packages/sql`, `packages/kv`, `packages/file-system`, `packages/sdk`, `apps/password-manager`, and `apps/logger`.
- **Deletions:** RAR `StorageAuthorizationDetail` request code and query-string `access_token` socket URL construction.
- **Compatibility:** Update package exports directly with no compatibility shims or dual auth paths.
- **Non-goals:** `apps/management` admin API cutover (Ticket 08) or changes to account-free direct browser sync.

## Current evidence and qualification limits

`packages/sdk` requests RAR `StorageAuthorizationDetail` tokens, has no signed-in KV attachment, and opens `/storage?access_token=...` and `/storage/filesystems/{id}/sync?access_token=...` with query-string tokens.

## Comments
