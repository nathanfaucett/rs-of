# of — Offline-first applications

`of` builds local-first applications with OAuth 2.0 / OpenID Connect identity, user- and application-owned data, shared synchronization Devices, and durable offline storage.

The reference workflow is an encrypted password vault that works on one Device without an account and can later synchronize through a user-controlled Sync Server. See the [product goal and north-star workflow](docs/goal.md).

## Current status

The repository is migrating to the [accepted target architecture](docs/architecture.md). Target design is not a claim of completed implementation.

| Area                                   | Current state                                                                                                                                                                                                                                                                                                                                                                  |
| -------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Local unified backend                  | First-run setup over Portless HTTPS: create an Installation or join one as a Device                                                                                                                                                                                                                                                                                            |
| OIDC and remote Storage SQL/KV         | Local unified composition covers discovery, consent/PKCE sign-in, and Storage SQL/KV; broader browser qualification is incomplete                                                                                                                                                                                                                                              |
| Local encrypted password vault         | Development reference application, not a production password manager                                                                                                                                                                                                                                                                                                           |
| Shared multi-User Installation Devices | Installation-level Device lifecycle and Storage-owned SQL/KV/filesystem Selection are implemented; SQL/KV replication, local filesystem deselection/Residency boundaries, and Storage-authorized connected-peer filesystem metadata exchange have focused runtime coverage; broader filesystem synchronization, offline convergence, and complete revocation are not qualified |
| Two-Device offline convergence         | Not qualified                                                                                                                                                                                                                                                                                                                                                                  |
| Browser synchronization                | Real-backend Chromium acceptance covers encrypted upload and edits, clean-profile restore after a cold Unified Node restart, offline history merge, and sign-out. Broader browser support remains incomplete                                                                                                                                                                   |
| Linux FUSE mounts                      | Full Residency only; filesystem Selection and local deselection/Residency boundaries have focused tests; shared-Replica synchronization is not qualified                                                                                                                                                                                                                       |
| Independent and desktop deployments    | Can create a first Installation. An existing Installation admits Devices, not additional server authorities.                                                                                                                                                                                                                                                                   |

GitHub Actions records current and historical check results.

To add a Device to an existing Installation, use the [Device API](openapi/device.json). A User with the required Management permission can request pairing through an approved Device. The new endpoint signs the approval payload with its Ed25519 key; an authorized User submits that proof to approve it. Device approval and Management authorization do not grant Resource access. Storage owns SQL, KV, and filesystem Selection for an exact User/Application/Resource-kind/Resource-ID/Device tuple. The Management Storage view reports Replica readiness for the local Node. Remote Device readiness is unknown. Focused tests cover exact Selection authorization, connected-peer SQL replication for multiple Users, KV history replication across multiple Users and Applications, local filesystem deselection/Residency boundaries, and selected filesystem catalog and metadata exchange through Storage. Broader filesystem synchronization, offline convergence, and complete revocation are not qualified here.

## Peer signaling

The [signaling server](services/signaling-server/README.md) provides transient Room presence and addressed setup messages over WebSocket. Run it standalone or use the [Unified endpoint](services/unified-server/README.md#peer-signaling). It does not require an Installation. The [signaling client](packages/signaling-client/README.md) does not manage approvals or WebRTC.

The [application SDK](packages/sdk/direct-peer-transport.md) opens a browser transport only after mutual approval. `syncDevices` owns the Room, approvals, connections, and retries; the application supplies its open stores. See [Build an offline-first app](packages/sdk/offline-app.md). Local Chromium QR pairing covers [Password Manager direct vault sync](apps/password-manager/README.md#device-settings) and [Logger direct Log record and image sync](apps/logger/README.md#device-settings). Established SQL, KV, and File System owner workflows have separate coverage. Native, WAN, and signed-in Storage workflows are not qualified by this device test.

A Room meets only on a signaling server. The applications use the project's server, `wss://of.nathanfaucett.com/signaling`, unless the User saves another one or a build configures a Node. Set `PUBLIC_SIGNALING_URL` to change the default of a build. The Pages workflow reads it from the repository variable of the same name.

## Local backend

Prerequisites are defined by `rust-toolchain.toml`, `Cargo.toml`, and `.nvmrc`. Install `just` and pnpm (the version in `package.json`) for the full development workflow.

First-run setup requires Unix. If Portless is not running, start the trusted HTTPS proxy on the development port:

```bash
pnpm exec portless proxy start --port 1355
```

Start the backend and the two apps in separate terminals:

```bash
just unified
pnpm apps:dev
```

Open the [management UI](https://management.localhost:1355). Choose **Start a new Installation** or **Join an existing Installation**, enter the protected Node code from the private file whose path the server prints, then select **Continue**. The browser reuses that code in memory only. Reenter it if setup resumes after a reload or an OIDC sign-in redirect. Portless can prefix these hostnames in a Git worktree; use the URLs it prints. You do not need to set environment variables.

- **Create** sets the first administrator and starts the services with shared local control state. Resource Replicas use the Device-configured local root. It does not expose owner setup routes or seed accounts. The Node pushes readiness updates to the app.
- **Join** takes one existing Unified Node URL. Confirm trust, then use an Installation administrator account to request pairing and approve the Device. Approval survives restart. The joined Node starts native SQL replication using retained Device state. Storage still requires exact Selection on both Devices. Join exposes limited local SQL access for selected owner Replicas. It does not start a new IdP or Management authority, create accounts, grant Resource access, or select Resources. This is not Sync Server sign-in or Direct browser sync.

After sign-in, use the sidebar or mobile bottom navigation to switch between Dashboard, Applications, Devices, Storage, and Users. Use **Settings** to check or change service addresses. Approve Devices in **Devices** and select resources for replication in **Storage**.

The [Password Manager](https://password-manager.localhost:1355) can use local vaults immediately. For sign-in it reads the selected IdP and Storage from the [Node setup descriptor](openapi/node.json) after setup completes.

[Logger](apps/logger/README.md) records personal Logs offline. After sign-in it can synchronize records and image files through Storage.

Restart with the same data root and public URLs to continue setup or use a completed Installation. The default root is `.data`. The server rejects previous split-database and seeded roots without modifying them. See [local setup and recovery](services/unified-server/README.md).

## Repository map

| Path        | Contents                                                                          |
| ----------- | --------------------------------------------------------------------------------- |
| `services/` | IdP, Management, Device, Storage, shared models, servers, and generated clients   |
| `db/`       | `ofdb-sql` and `ofdb-kv`, their engines, persistence adapters, and sync protocols |
| `fs/`       | Offline-first filesystem                                                          |
| `net/`      | Iroh endpoint, pairing, mesh, and byte-stream support                             |
| `packages/` | TypeScript clients and browser wrappers                                           |
| `apps/`     | Management UI, Password Manager reference application, and Logger                 |
| `openapi/`  | Generated HTTP contracts                                                          |
| `scripts/`  | Cross-package and cross-crate tooling only                                        |

This checkout is canonical. Do not copy changes to sibling `ofdb`, `ofnet`, or `offs` repositories.

## Development

```bash
# Rust
just build
just test
just clippy
just crap

# TypeScript dependencies
pnpm install --frozen-lockfile --ignore-scripts

# Frontend dependency builds (WASM and generated clients)
pnpm frontend:prepare
```

`pnpm frontend:prepare` builds all workspace package artifacts (WASM and TypeScript outputs). It needs `wasm-pack` and the `wasm32-unknown-unknown` Rust target. Turborepo runs the `build` task for each package under `packages/`, uses the workspace dependency graph, and keeps a local-only cache in `.turbo/cache` (no remote cache). Use change-appropriate focused checks during development. See [Contributing](CONTRIBUTING.md).

Apps and packages import the generated output of their workspace dependencies (`dist/`, `esm/`, `types/`), not the source. `pnpm packages:prepare` rebuilds those TypeScript workspace dependencies. The root `dev` and `build` scripts run it first. Run `pnpm packages:prepare` by hand after you change code under `packages/` and before `pnpm check` or `pnpm test`.

GitHub Pages publishes both apps and their downloads at `https://nathanfaucett.github.io/rs-of/`. The Pages root lists each app from its `apps/<app>/pages.json`; see [docs/pages.md](docs/pages.md).

## Container images

CI builds these images in parallel with tests. It pushes to GHCR only from the `main` branch and tags them `main` and `sha-<commit>`. Published images can come from a run whose tests are still pending or later fail:

- `ghcr.io/nathanfaucett/rs-of/unified-server`
- `ghcr.io/nathanfaucett/rs-of/idp-server`
- `ghcr.io/nathanfaucett/rs-of/management-server`
- `ghcr.io/nathanfaucett/rs-of/device-server`
- `ghcr.io/nathanfaucett/rs-of/storage-server`
- `ghcr.io/nathanfaucett/rs-of/signaling-server`
- `ghcr.io/nathanfaucett/rs-of/identity-database`
- `ghcr.io/nathanfaucett/rs-of/device-database`
- `ghcr.io/nathanfaucett/rs-of/ofdb-sql-server`
- `ghcr.io/nathanfaucett/rs-of/ofdb-kv-server`

Pull requests build the images without pushing them. Each image is a target in the root `Dockerfile`.

The separate composition uses `identity-database` and `device-database` for domain SQL migrations. The generic `ofdb-sql-server` and `ofdb-kv-server` images serve their database protocols on ports `8081` and `8080`, respectively. They are not substitutes for the domain database owners. Filesystem Resources use Storage; there is no standalone filesystem server image.

No image uses Portless. Put your own TLS proxy (traefik, Caddy, nginx) in front of the HTTP listeners; exact advertised HTTPS origins come from the environment or the mounted config. `PORT` overrides configured ports. The separate composition keeps its plain HTTP SQL listeners on loopback.

```bash
docker run --rm -p 8080:8080 \
  -e PUBLIC_BASE_URL=https://node.example.com \

  -v of-node:/app/data \
  ghcr.io/nathanfaucett/rs-of/unified-server:main
```

Run one of the two compositions at a time (see below). Each service container reads its own config from the compose volume; pass environment variables for origins. These URL settings do not change the listener address. The IdP image sets `local_private_keys: true` by default: issuer keys live in `/app/data/idp-keys.redb` so the image boots without a platform credential store. Remove the flag to use the OS credential store instead. The signaling image listens on `127.0.0.1:8080`; `HOST` changes the listen host and `PORT` the port.

### Compose examples

Two compositions run the local examples over HTTP. Put an HTTPS proxy in front of them for deployment:

- `docker-compose.separate.yml` runs the independent services with host networking so service-to-service HTTP stays on loopback. The IdP and Management share `identity.redb`; the Device service uses `devices.redb`. Domain-aware SQL owners run each file and use plain loopback HTTP for the SQL endpoints. The service configurations live in `config/separate/`.
- `docker-compose.unified.yml` runs one unified Node, which also serves peer signaling at `/signaling/v1/ws`.

The separate service group is intentionally stateful. Supply the service credentials from an already completed owner setup:

| Service    | Variables                                                                                                                                                              |
| ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Management | `MANAGEMENT_IDP_CLIENT_ID`, `MANAGEMENT_IDP_CLIENT_SECRET`; optional `MANAGEMENT_PERMISSION_EVALUATOR_CLIENT_ID`                                                       |
| Device     | `DEVICE_IDP_CLIENT_ID`, `DEVICE_IDP_CLIENT_SECRET`; optional `DEVICE_PERMISSION_EVALUATOR_CLIENT_ID`                                                                   |
| Storage    | `STORAGE_IDP_OAUTH_CLIENT_ID`, `STORAGE_IDP_OAUTH_CLIENT_SECRET`, `STORAGE_DEVICE_OAUTH_CLIENT_ID`, `STORAGE_DEVICE_OAUTH_CLIENT_SECRET`, `STORAGE_DEVICE_ENDPOINT_ID` |

The IdP configuration in [`config/separate/idp.yaml`](config/separate/idp.yaml) must also contain the retained `oauth2.local_signer` binding. Do not put private keys or setup secrets in the file.

```sh
export MANAGEMENT_IDP_CLIENT_ID=...
export MANAGEMENT_IDP_CLIENT_SECRET=...
export DEVICE_IDP_CLIENT_ID=...
export DEVICE_IDP_CLIENT_SECRET=...
export STORAGE_IDP_OAUTH_CLIENT_ID=...
export STORAGE_IDP_OAUTH_CLIENT_SECRET=...
export STORAGE_DEVICE_OAUTH_CLIENT_ID=...
export STORAGE_DEVICE_OAUTH_CLIENT_SECRET=...
export STORAGE_DEVICE_ENDPOINT_ID=...
docker compose -f docker-compose.separate.yml up -d

docker compose -f docker-compose.unified.yml up -d
```

Run one composition at a time. The independent services bind directly to loopback ports 3000–3003, and signaling is `ws://127.0.0.1:8080`. The separate composition currently requires Docker host networking; use the unified composition if your Docker host does not support it. The unified compose listener is also on `127.0.0.1:8080`. Set `PUBLIC_BASE_URL` to the Node API's HTTPS URL. If it includes a path, configure the TLS proxy to strip that prefix before forwarding requests. `UI_PUBLIC_URI` is the separate HTTPS URL for the Management app and defaults to `https://nathanfaucett.github.io/rs-of/management`. Neither URL can contain credentials, a query, or a fragment. The images do not serve the browser apps.

Use `http://127.0.0.1:8080/health` for Docker or Kubernetes liveness probes. The Unified Node returns `200 OK` with `ok` even before Installation setup. This checks the HTTP listener, not service readiness. For setup status, request `http://127.0.0.1:8080/setup/node`. On the Unified Node, `/idp/health`, `/management/health`, `/device/health`, and `/storage/health` return `503 Service Unavailable` when the local service has not started. When it starts, its own health handler responds. Joining an Installation does not start a local IdP.

To see the signaling failure, stop the standalone service and reload **Settings → Devices**: `docker compose -f docker-compose.separate.yml stop signal`. The page reports that the signaling server is unreachable, because a Room cannot meet without it.

## Documentation

- [Goal, north-star workflow, and milestones](docs/goal.md)
- [Target architecture and ownership](docs/architecture.md)
- [GitHub Pages releases](docs/pages.md)

- [Glossary map](GLOSSARY-MAP.md)
- [Contributing](CONTRIBUTING.md)
- [System tests](tests/system/README.md)

## License

Licensed under either [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option.
