# Storage-backed services and standard OIDC

Status: ready-for-agent

Work status: open

Milestones: [M3](../../docs/goal.md#m3--server-sync-and-management) and [M4](../../docs/goal.md#m4--additional-resource-and-client-support) in the [product goal](../../docs/goal.md)

## Goal

`Storage` owns all persisted SQL, KV, and File System data as Resources. It replicates those Resources across Nodes and Devices.

All backend services (`IdP`, `Management`), frontend apps (`Management`, `Password Manager`, `Logger`), and external custom apps use `Storage` over WS/HTTP. They use the `ofdb-sql`, `ofdb-kv`, and `offs` `Database` and `Client` interfaces with standard OIDC JWTs.

This project is unreleased. Do not add compatibility shims, legacy paths, migrations, or dual implementations. Delete superseded code and files in place. Keep every owned protocol, wire format, digest domain, and persisted format at version 1. Do not put version numbers in names. Reset local development data when formats change.

## Problem

The backend currently splits persistence, authentication, and replication between two paths:

| Area                  | Current                                                                                                                | Target                                                                                                          |
| --------------------- | ---------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| Data ownership        | `data-node` holds hardcoded `Identity`, `SigningKeys`, `Policy`, and `Devices` stores; `Storage` holds user Resources. | `Storage` holds all SQL, KV, and File System data as Resources.                                                 |
| Node replication      | `data-node` runs three sync loops (`AccountStores`, `NodeGroup`, and `Storage` Resources) with domain callbacks.       | `Storage` runs one Resource replication engine over `ofnet` using declarative `ofdb-sql` conflict settlement.   |
| Service persistence   | Direct `.redb` files, Unix sockets, or `data-node` mTLS gRPC with pinned leaf certificates.                            | Stateless `ofdb-sql`, `ofdb-kv`, and `offs` `Client` handles over `Storage` WS/HTTP with OIDC JWTs.             |
| Token validation      | Live HTTP `POST /oauth2/introspect` calls on request, response, and 5-second WebSocket checks.                         | Local JWT verification via standard OIDC discovery and cached JWKS (with rate-limited `kid`-miss refresh).      |
| Service accounts      | `Storage` rejects `PrincipalType::Client` tokens and requires custom RAR `authorization_details`.                      | `Storage` accepts User and `client_credentials` `sub` principals uniformly with `storage:read`/`storage:write`. |
| Cross-service sharing | Shared `.redb` handles in Unified, or HTTP callbacks (`ManagementPermissionClient`, `active_user`) when split.         | Shared system Application Resources and direct active `ResourceGrant`s in `Storage`.                            |
| Admin API surface     | Split across `idp-server`, `management-server`, `device-server`, and `storage-server`.                                 | `Management` serves all administrative CRUD endpoints; `device-server` is deleted.                              |

## Architecture Decisions

### 1. Three Installation services (`Storage`, `IdP`, `Management`) plus stateless `Signaling`

- **`Storage` absorbs `data-node`.** Every Node runs `Storage`. It holds Resource replicas, serves OIDC-protected HTTP/WS for `Client` and `Database`, and runs `ofnet` (Iroh) Node-to-Node replication.
- **`IdP` serves only OAuth 2.0 / OIDC protocol and login/consent routes** (`/.well-known/*`, `/oauth2/*`, `/userinfo`). It holds no local database files.
- **`Management` serves all administrative CRUD endpoints** for Users, Applications, OAuth Clients, issuer key rotation requests, Roles, Permissions, Assignments, Devices/Nodes, and Storage catalog inventory. It holds no local database files. Standalone `device-server` is retired.
- **`Signaling`** stays stateless in-memory Room presence for account-free Direct Sync.
- **`Unified`** runs `IdP`, `Management`, `Storage`, and optional `Signaling` in one process through the exact same OIDC and `Storage` contracts.

### 2. Standard OIDC JWTs and local JWKS verification

- `IdP` signs JWTs with `ES256` (NIST P-256, `p256` `no_std`) instead of `ES256K` (`secp256k1`).
- `IdP` publishes RFC 7517 `base64url` (`URL_SAFE_NO_PAD`) JWKs at `/.well-known/jwks.json` with cacheable headers. Browser WebCrypto (`crypto.subtle`) and standard OIDC libraries verify these keys directly.
- Access JWTs carry standard claims (`iss`, `sub`, `aud`, `exp`, `nbf`, `iat`, `client_id`, `application_id`) and OAuth2 scopes (`storage:read`, `storage:write`).
- `Storage` and `Management` verify JWTs locally against OIDC discovery and cached JWKS. They refresh JWKS once on an unknown `kid` with rate limits to prevent flood requests. Request-path `/oauth2/introspect` calls are deleted.
- `Storage` treats `sub` identically for Users and `client_credentials` service accounts under namespace `(sub, application_id)`. `PrincipalType::User`-only gates and custom RAR `StorageAuthorizationDetail` requirements are deleted.

### 3. Zero-bypass setup and cold-restart OIDC bootstrap

- Setup generates local `IdP` signing key material (`idp-signing.secret` and bootstrap `ES256` issuer key).
- `IdP` starts first, serves `/.well-known/openid-configuration` and `/.well-known/jwks.json`, and self-signs its `idp` service-account JWT.
- Setup and cold restarts then connect to `Storage` through standard OIDC JWT validation. `Storage` contains no auth backdoors or setup bypasses.

### 4. One system Application and shared system Resources

- One built-in system Application (`of:management`) contains the Management UI public OAuth Client and confidential `client_credentials` service-account Clients (`idp`, `management`, `storage`).
- `ResourceGrant` supports direct active grants (`ReadOnly` or `ReadWrite`) within an Application. Wrapped-key grants stay available for encrypted user vaults.
- System Resources live in `Storage` under the system Application:

| Resource          | Kind | Contents                                                                                                                                        | Service access                                  |
| ----------------- | ---- | ----------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------- |
| `identity`        | SQL  | `users`, `user_emails`, `user_phone_numbers`, `applications`, `clients`, public `keys`, `issuer_keys`, `key_rotation_requests`                  | `IdP` `ReadWrite`, `Management` `ReadWrite`     |
| `credentials`     | SQL  | `local_user_password_verifiers`, `local_client_secret_verifiers`, `oauth2_authorization_codes`, `oauth2_user_consents`, `oauth2_refresh_tokens` | `IdP` `ReadWrite`, `Management` `ReadWrite`     |
| `signing-keys`    | KV   | Private signing keys encrypted with `IdP`'s local deployment secret                                                                             | `IdP` `ReadWrite` only                          |
| `policy`          | SQL  | `roles`, `permissions`, `role_permissions`, `application_user_roles`, `administrator_provisioning`                                              | `Management` `ReadWrite`                        |
| `node-group`      | SQL  | Node group members, removals, and Sync Rules                                                                                                    | `Storage` `ReadWrite`, `Management` `ReadWrite` |
| `node-pairing`    | KV   | Local Node endpoint addresses, live pairing invitations, offers, and confirmations                                                              | `Storage` `ReadWrite`, `Management` `ReadWrite` |
| `storage-catalog` | SQL  | SQL, KV, and File System Resource catalogs and `ResourceGrant`s                                                                                 | `Storage` `ReadWrite`, `Management` `ReadWrite` |

- Cross-process runtime actions coordinate through shared `Storage` Resources and `sync_changes()` subscriptions, with no custom service-to-service RPCs:
  - `Management` writes a row to `key_rotation_requests` in `identity`; `IdP` watches it and executes issuer key rotation.
  - `Management` writes pairing intents/confirmations to `node-pairing` and updates `node-group`; `Storage` watches them and drives live Iroh UDP pairing.
- Node replication rules:
  - Every member Node replicates `node-group`.
  - Full Nodes (no Sync Rule) replicate all system Application Resources and all user Application Resources.
  - Limited Nodes (with a Sync Rule) replicate `node-group` and only matching `(User, Application)` Resources. They never receive other system Application Resources. When a rule narrows, the Node deletes excluded copies only after a full Node confirms a copy.

### 5. Data-layer conflict settlement in `ofdb-sql`

- Column merge rules live declaratively in SQL schema metadata: `LWW` (default deterministic winner), `MIN`, `INTERSECT`, `CLEAR`, and `KEEP_CONFLICT`.
- `ofdb-sql` settles concurrent CRDT values deterministically during history import/apply on both native and browser WASM backends.
- `Storage` contains no service-specific conflict callbacks.

### 6. Unified `Client` and `Database` protocols over `Storage` WS/HTTP

- Native and backend callers authenticate with `Authorization: Bearer <jwt>`.
- Browser WebSockets authenticate in the attach handshake and renew JWTs in-band before `exp`. Query-string `access_token` URLs are deleted.
- **Remote `Client` protocol** backs stateless backend services and online app clients:
  - SQL: queries, SQL text, interactive streaming transactions, schema inspection, and conflict inspection/resolution.
  - KV: `get`, `set`, `delete`, `scan`, `scan_prefix`, `scan_all`, streaming transactions, `ensure` by creation key, and `watermark`.
  - File System: `entry`, `list`, `read`, `write`, `append`, `delete`, `create_dir`, `rename`, and streaming reads.
- **`Database` / `FileSystem` WS sync protocol** backs offline-first apps and custom apps across SQL, KV, and File System.

## What Is Deleted

- `data-node` `services.json` mTLS gRPC server, leaf-certificate pinning, `Store` enum, `AccountStores`, `Resources` gRPC proxy, `Group` gRPC proxy, and `data-node` dependencies on `idp-service` and `management-service`.
- `services/device-server`, `services/device-service`, `services/device-client`, `packages/device-client`, and `openapi/device.json`.
- `ES256K` (`secp256k1` / `k256` / `bip32`) JWT signing and standard-Base64 (`STANDARD_NO_PAD`) JWK coordinate encoding.
- Request-path `/oauth2/introspect` clients, `HostedControlPlane`, `ManagementPermissionClient`, and `storage_server::IdpClient`.
- Direct cross-service `.redb` file and Unix-socket sharing (`identity_socket`, `identity_database_path`, `services/db/src/node.rs`).
- `GET /storage/catalog/resources` on `storage-server` (moved to `Management`).
- `idp-server` admin CRUD routes (`/users*`, `/applications*`, `/clients*`, `/issuer-keys/rotate`).
- Callback-based `Database::settle_conflicts`, `idp_service::ofdb::settle`, and `management_service::ofdb::settle`.
- Protocol/format version numbers, shims, and dual readers.

## Out of Scope

- Changes to account-free direct browser WebRTC sync or `signaling-service`.
- Table-level or folder-level ACLs inside one Resource.
- Compatibility migrations for earlier `.redb` stores, pairings, or wire formats.
- Global immediate revocation across disconnected Devices or Nodes.

## Work

1. [01. Add declarative SQL conflict settlement to `ofdb-sql`](issues/01-declarative-sql-conflict-settlement.md) — can start now.
2. [02. Switch IdP to ES256 OIDC JWTs and add a local JWKS verifier](issues/02-standard-oidc-jwt-and-jwks-verifier.md) — can start now.
3. [03. Support direct Resource Grants and system catalog in Storage](issues/03-direct-resource-grants-and-system-catalog.md) — after 02.
4. [04. Unify Storage WS/HTTP Client and sync protocols](issues/04-unified-storage-client-and-sync-protocols.md) — after 02 and 03.
5. [05. Update frontend SDK and apps for unified OIDC Storage](issues/05-frontend-sdk-unified-storage-sync-and-clients.md) — after 02 and 04.
6. [06. Merge data-node replication and pairing into Storage](issues/06-merge-data-node-into-storage-replication.md) — after 01, 03, and 04.
7. [07. Convert IdP to stateless Storage Clients and zero-bypass bootstrap](issues/07-stateless-idp-and-zero-bypass-bootstrap.md) — after 01, 02, and 04.
8. [08. Consolidate Management admin API and retire device-server](issues/08-consolidate-management-admin-api-and-retire-device-server.md) — after 03, 04, 06, and 07.
9. [09. Rewire Unified, deployments, docs, and system qualification](issues/09-unified-composition-deployments-and-system-qualification.md) — after 05, 06, 07, and 08.
