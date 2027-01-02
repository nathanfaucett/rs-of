# 07. Convert IdP to stateless Storage Clients and zero-bypass bootstrap

Status: ready-for-agent

Work status: open

Blocked by: 01, 02, 04

Milestone: [M3](../../../docs/goal.md#m3--server-sync-and-management)

Spec: [Storage-backed services and standard OIDC](../spec.md)

## What to build

Convert `idp-service` and `idp-server` to run completely statelessly over remote `ofdb_sql::Client` and `ofdb_kv::Client` handles connected to `Storage` WS/HTTP using `IdP`'s `client_credentials` OIDC service account.

Split `IdP` persistence into three system Application Resources with declarative column conflict rules (Ticket 01):

- `identity` (SQL): `users`, `user_emails`, `user_phone_numbers`, `applications`, `clients`, public `keys`, `issuer_keys`, and `key_rotation_requests`.
- `credentials` (SQL): `local_user_password_verifiers`, `local_client_secret_verifiers`, `oauth2_authorization_codes`, `oauth2_user_consents`, and `oauth2_refresh_tokens`.
- `signing-keys` (KV): private `ES256` signing keys encrypted with `IdP`'s local deployment secret (`idp-signing.secret`).

Implement zero-bypass setup and cold-start bootstrap:

- Setup writes local `IdP` bootstrap signing material (`idp-signing.secret` and active `ES256` issuer key).
- On start, `IdP` serves `/.well-known/openid-configuration` and `/.well-known/jwks.json` first, self-signs its `idp` service-account JWT, and connects to `Storage` through standard OIDC JWT verification.
- On fresh setup, `IdP` provisions the system Application (`of:management`), service-account Clients (`idp`, `management`, `storage`), system Resources, and direct `ResourceGrant`s in `Storage`.
- `IdP` watches `key_rotation_requests` in `identity` via `sync_changes()` to execute issuer key rotation.

Remove all administrative CRUD routes and `/oauth2/introspect` service dependencies from `idp-server`.

## Acceptance checks

- [ ] Fresh setup and cold restart initialize and reopen `IdP` against `Storage` with zero local `.redb` files on `IdP` and zero OIDC verification bypasses in `Storage`.
- [ ] `idp-server` exposes only OAuth 2.0 / OIDC protocol and login/consent endpoints (`/.well-known/*`, `/oauth2/authorize*`, `/oauth2/token`, `/oauth2/userinfo`, `/oauth2/revoke`, `/oauth2/device/*`, `/oauth2/sessions/logout`, and consent approval/metadata). `openapi/idp.json` and generated clients reflect the slimmed API.
- [ ] Writing a row to `key_rotation_requests` in `identity` causes `IdP` to generate a new `ES256` issuer key, encrypt it in `signing-keys` KV, update local bootstrap key state and `issuer_keys`, and retire the old key so old tokens fail after JWKS refresh.
- [ ] Pointing `IdP` (with its backed-up signing secret/key material) at a synchronized full `Storage` replica Node after primary Node failure preserves accounts, passwords, and active sessions without re-running setup.
- [ ] `idp-server` admin routes (`/users*`, `/applications*`, `/clients*`, `/issuer-keys/rotate`), `/oauth2/introspect`, `ManagementPermissionClient` usage in `IdP`, and `idp_service::ofdb::settle` are deleted.

## Scope and non-goals

- **Owns:** `services/idp-service`, `services/idp-server`, `services/idp-client`, `packages/idp-client`, `services/setup`, and `openapi/idp.json`.
- **Compatibility:** Replace `IdP` schemas and OpenAPI contracts in place at version 1. Reset local development data.
- **Non-goals:** `Management` admin CRUD endpoints (Ticket 08) or Compose cutover (Ticket 09).

## Current evidence and qualification limits

`idp-server` currently registers 43 routes including User, Application, and Client CRUD (`services/idp-server/src/router/openapi_router.rs`). `services/idp-service/src/ofdb/schema.rs` mixes public models and secret verifiers in one SQL database. `IdP` opens local `.redb` files or `data-node` mTLS gRPC directly.

## Comments
