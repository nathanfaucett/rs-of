# 08. Consolidate Management admin API and retire device-server

Status: ready-for-agent

Work status: open

Blocked by: 03, 04, 06, 07

Milestone: [M3](../../../docs/goal.md#m3--server-sync-and-management)

Spec: [Storage-backed services and standard OIDC](../spec.md)

## What to build

Make `management-server` the single stateless administrative HTTP service for the Installation.

- Validate admin User JWTs locally with the standard OIDC JWKS verifier (Ticket 02).
- Evaluate RBAC permissions against the `policy` SQL Resource.
- Execute all administrative operations through remote `Storage` `Client`s (Ticket 04) using `Management`'s `client_credentials` service account (`ReadWrite` grants on `policy`, `identity`, `credentials`, `node-group`, `node-pairing`, and `storage-catalog`).
- Move User CRUD (including password reset, MFA, block, and consents), Application and OAuth Client CRUD, issuer key rotation requests, Device/Node operations (list, invite, confirm, rename, Sync Rule, remove), and Storage Resource catalog inventory onto `management-server`.
- Update `apps/management` to use `@ofsdk/management-client` alone for administration.
- Delete `services/device-server`, `services/device-service`, `services/device-client`, `packages/device-client`, and `openapi/device.json`.

## Acceptance checks

- [ ] `management-server` runs with zero local database files and serves all User, Application, OAuth Client, issuer key rotation, Role/Permission/Assignment, Device/Node, and Storage inventory operations via `Storage` `Client`s.
- [ ] Unauthorized and non-admin requests receive `401` / `403` from local OIDC JWKS verification and `policy` RBAC evaluation with zero HTTP calls to `IdP`.
- [ ] `apps/management` completes setup, sign-in, User/Application/Client CRUD, Role/Permission management, Node invitation/confirmation/Sync Rule updates, and Storage inventory browsing against `Management`.
- [ ] `services/device-server`, `services/device-service`, `services/device-client`, `packages/device-client`, `openapi/device.json`, `HostedControlPlane`, `ManagementPermissionClient`, `identity_socket`, `identity_database_path`, `management_service::ofdb::settle`, and `GET /storage/catalog/resources` on `storage-server` are deleted.
- [ ] `openapi/management.json` and generated Rust/TypeScript Management clients match the consolidated contract.

## Scope and non-goals

- **Owns:** `services/management-service`, `services/management-server`, `services/management-client`, `packages/management-client`, `apps/management`, `openapi/management.json`, and removal of `device-*` crates, packages, and contracts.
- **Compatibility:** Replace Management contracts directly at version 1. Do not keep forwarding routes or aliases on `idp-server`, `device-server`, or `storage-server`.
- **Non-goals:** `unified-server`, Dockerfile, Compose, and system qualification updates (Ticket 09).

## Current evidence and qualification limits

Admin endpoints are currently split across `idp-server`, `management-server`, `device-server`, and `storage-server`. `management-server` only serves 18 role and permission routes and relies on `identity_socket` or `data-node` mTLS gRPC plus `HostedControlPlane` HTTP introspection.

## Comments
