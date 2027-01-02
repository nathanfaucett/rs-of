# of — Offline-first applications

`of` is a toolkit for applications that work offline and sync between a User's devices. An application keeps SQL, KV, and File System data locally and can sync it directly from device to device. A Node is optional. It adds OAuth 2.0 / OpenID Connect accounts, server storage, sharing, and a management UI.

The reference workflow is an encrypted password vault that works on one device without an account, syncs directly to a second device, and can later sync through a user-controlled Sync Server. See the [product goal and north-star workflow](docs/goal.md).

## Start here

- To build an application, follow [Build an offline-first app](packages/sdk/offline-app.md). For other ways to sync, see [synchronization levels](docs/persistence-sync.md).
- To try the applications with a server, follow [Local backend](#local-backend).

## Local backend

Use a Unix host. Follow [Development](#development), then run these commands from the repository root. Start the proxy only if it is not already running.

```sh
pnpm exec portless proxy start --port 1355
```

Run the Node and apps in separate terminals:

```sh
just unified --data-dir .data/local-node
```

```sh
pnpm apps:dev
```

Portless prints the URLs for Unified, Management, Password Manager, and Logger. Use those URLs, including any worktree prefix. In Management, enter the protected Node code from the private file listed in the Node log. Follow [Unified setup](services/unified-server/README.md#set-up-and-restart) to create the first administrator. To add a Node to an existing Installation, see [Add a Node](services/data-node/README.md#add-a-node).

In Password Manager, [create and reopen a local vault](apps/password-manager/README.md#create-and-reopen-a-local-vault). Then [link it and restore it in a clean browser profile](apps/password-manager/README.md#sync-through-a-server). Use test data. Stop both commands with Ctrl+C. Restart with the same data root and URLs to keep the Installation.

## Current status

The repository is migrating to the [accepted target architecture](docs/architecture.md). Target design is not a claim of completed implementation.

| Area                                   | Current state                                                                                                                                                                                                                                                                                                                                                                                                |
| -------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Direct browser sync                    | Two paired Chromium profiles on loopback exchange application data without a Node. Connections between different networks and native transport are not qualified                                                                                                                                                                                                                                             |
| Local unified backend                  | First-run setup over Portless HTTPS: create an Installation                                                                                                                                                                                                                                                                                                                                                  |
| OIDC and remote Storage SQL/KV         | Local unified composition covers discovery, consent/PKCE sign-in, and Storage SQL/KV; broader browser qualification is incomplete                                                                                                                                                                                                                                                                            |
| Local encrypted password vault         | Development reference application, not a production password manager. Web, Chrome extension, Linux, and Android only. See the [platform limitations](apps/password-manager/README.md#supported-platforms)                                                                                                                                                                                                    |
| Shared multi-User Installation Devices | An administrator invites, confirms, renames and removes Nodes in Management. A removed Node stops syncing with members that learn of it. A Sync Rule limits a Node to chosen Applications and Users. A narrowed Node deletes data outside its rule after a full Node confirms a copy                                                                                                                         |
| Standalone data Node                   | A standalone Node joins an Installation with an invitation, syncs SQL, KV, and File System content over direct addresses, and converges after offline edits. It can hold the data of the four services in other processes. Nodes without a Sync Rule also sync accounts, policy and encrypted issuer keys, so the services can move to another Node. See the [data Node guide](services/data-node/README.md) |
| Two-Device offline convergence         | Not qualified                                                                                                                                                                                                                                                                                                                                                                                                |
| Browser synchronization                | Real-backend Chromium acceptance covers encrypted upload and edits, clean-profile restore after a cold Unified Node restart, offline history merge, and sign-out. Broader browser support remains incomplete                                                                                                                                                                                                 |
| Linux FUSE mounts                      | Full Residency only; local Residency boundaries have focused tests; shared-Replica synchronization is not qualified                                                                                                                                                                                                                                                                                          |
| Independent and desktop deployments    | Can create a first Installation. An existing Installation admits data Nodes, not additional servers.                                                                                                                                                                                                                                                                                                         |

GitHub Actions records current and historical check results.

## Repository map

| Start here                                                                                                                    | Use it for                        |
| ----------------------------------------------------------------------------------------------------------------------------- | --------------------------------- |
| [Management](apps/management/README.md), [Password Manager](apps/password-manager/README.md), [Logger](apps/logger/README.md) | Application workflows             |
| [Services](services/README.md) and [OpenAPI](openapi/)                                                                        | Service owners and HTTP contracts |
| [Databases](db/README.md), [File System](fs/README.md), [Networking](net/README.md)                                           | Rust interfaces                   |
| [TypeScript packages](packages/README.md) and [persistence synchronization](docs/persistence-sync.md)                         | Application integration           |
| [Configuration](config/README.md) and [container deployment](docs/deployment.md)                                              | Node and service operation        |
| [System tests](tests/system/README.md) and [Contributing](CONTRIBUTING.md)                                                    | Local checks and validation       |
| [Goal](docs/goal.md), [target architecture](docs/architecture.md), and [glossaries](GLOSSARY-MAP.md)                          | Product scope and ownership       |

The [signaling server](services/signaling-server/README.md) supplies Room presence for [direct browser sync](packages/sdk/direct-peer-transport.md). It can run alone or [in Unified](services/unified-server/README.md#peer-signaling). The applications use the project's server, `wss://of.nathanfaucett.com/signaling`, unless the User saves another one or a build configures a Node. Set `PUBLIC_SIGNALING_URL` to change the default of a build. The Pages workflow reads it from the repository variable of the same name.

## Development

```bash
just doctor             # Report missing tools and libraries
just setup              # Install dependencies and build the frontend packages
just check              # Formatting, lint, and types
just test               # All package, app, Rust, and browser suites
just test @ofsdk/sdk    # One package
just test ofdb-btree    # One crate
```

Run `just` to list every recipe. CI runs the same recipes. See [Contributing](CONTRIBUTING.md) for the checks each change needs.

`pnpm frontend:prepare` builds all workspace package artifacts (WASM and TypeScript outputs). It needs `wasm-pack` and the `wasm32-unknown-unknown` Rust target. Turborepo runs the `build` task for each package under `packages/`, uses the workspace dependency graph, and keeps a local-only cache in `.turbo/cache` (no remote cache).

Apps and packages import the generated output of their workspace dependencies (`dist/`, `esm/`, `types/`), not the source. `pnpm packages:prepare` rebuilds those TypeScript workspace dependencies. The root `dev`, `build`, `check`, and `test` scripts and the `just check` and `just test` recipes rebuild stale packages first. Run `pnpm packages:prepare` by hand only before you run a script inside one package.

GitHub Pages publishes Management, Password Manager, Logger, and their available downloads at `https://nathanfaucett.github.io/rs-of/`. The Pages root lists each app from its `apps/<app>/pages.json`; see [docs/pages.md](docs/pages.md).

## License

Licensed under either [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option.
