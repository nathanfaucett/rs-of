# 09. Rewire Unified, deployments, docs, and system qualification

Status: ready-for-agent

Work status: open

Blocked by: 05, 06, 07, 08

Milestone: [M3](../../../docs/goal.md#m3--server-sync-and-management) and [M4](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Storage-backed services and standard OIDC](../spec.md)

## What to build

Rewire `unified-server`, `justfile`, `config/`, `Dockerfile`, `docker-compose.unified.yml`, and `docker-compose.separate.yml` around the three-service composition (`IdP`, `Management`, `Storage`, plus optional `Signaling`).

- Both Unified and separate-container deployments run the same zero-bypass OIDC setup and `Storage` WS/HTTP `Client` connections.
- Remove manual `.redb` file copy steps and `OF_CERTIFICATES` mTLS `services.json` requirements.
- Only `Storage` Nodes mount data volumes. `IdP` mounts only its private signing secret/bootstrap key directory.
- Add end-to-end qualification for Node failover and for a custom external OIDC application using `Storage` SQL, KV, and File System Resources.
- Update stable documentation (`README.md`, `docs/architecture.md`, `docs/deployment.md`, `GLOSSARY.md`, `GLOSSARY-MAP.md`, service `README.md` / `docs/`, `CONTRIBUTING.md`) to match implemented behavior.

## Acceptance checks

- [ ] `unified-server` and `docker-compose.separate.yml` both complete fresh first-run setup without pre-seeded `.redb` volume copies or mTLS service certificates. Only `Storage` Nodes hold data volumes and `IdP` holds its private signing secret.
- [ ] System failover test stops primary `Storage` Node A, points stateless `IdP` and `Management` at synchronized full `Storage` Node B, restarts them, and verifies existing sessions, sign-in, vault sync, and administration continue working.
- [ ] Dedicated integration test registers a new external OIDC application client and exercises SQL, KV, and File System `Client` and `Database` sync against `Storage` using standard `ES256` OIDC tokens.
- [ ] `just check`, `just openapi-check`, `just test`, `just test-sync`, and `just test-extension` pass.
- [ ] `pnpm check:docs` passes with zero broken links and zero references from stable docs to `.scratch` or `.tmp`.

## Scope and non-goals

- **Owns:** `services/unified-server`, `tests/`, `config/`, `Dockerfile`, `docker-compose.unified.yml`, `docker-compose.separate.yml`, `justfile`, and stable Markdown documentation.
- **Deletions:** `services/unified-server/src/node_idp.rs` direct `SharedHost` wiring, obsolete `config/device/` and `config/separate/` mTLS settings, and `just device` recipe.
- **Compatibility:** Keep persisted and wire formats at version 1. Do not add migration helpers from pre-cutover `.redb` layouts.
- **Non-goals:** New product features outside the accepted architecture.

## Current evidence and qualification limits

`services/unified-server/src/node_runtime.rs` shares `EmbeddedDatabase` handles directly in memory between `IdP`, `Management`, `Device`, and `Storage`. `docker-compose.separate.yml` and `docs/deployment.md` require pre-copied `.redb` files, four services plus `data-node`, and `OF_CERTIFICATES` mTLS leaf pins.

## Comments
