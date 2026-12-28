# TypeScript packages

Workspace packages for browser and application clients. Some packages wrap this
repository's Rust crates through WebAssembly.

## Package status

**Publishable** means that `package.json` does not mark the package as private. It
does not mean that the package is published to npm.

### Publishable packages

| Package                        | Directory                        | Purpose                                       |
| ------------------------------ | -------------------------------- | --------------------------------------------- |
| `@ofsdk/device-client`         | `packages/device-client`         | Device authority API client                   |
| `@ofsdk/idp-client`            | `packages/idp-client`            | Identity provider API client                  |
| `@ofsdk/management-client`     | `packages/management-client`     | Management API client                         |
| `@ofsdk/native-fetch`          | `packages/native-fetch`          | Native application fetch bridge               |
| `@ofsdk/oidc-client`           | `packages/oidc-client`           | OpenID Connect client                         |
| `@ofsdk/sql`                   | `packages/sql`                   | SQL over IndexedDB with WASM                  |
| `@ofsdk/storage-client`        | `packages/storage-client`        | Storage REST and WebSocket client             |
| `@ofsdk/storage-db-collection` | `packages/storage-db-collection` | Storage-backed TanStack DB collections        |
| `@ofsdk/svelte-headless`       | `packages/svelte-headless`       | Svelte 5 headless utilities                   |
| `@ofsdk/ui`                    | `packages/ui`                    | Shared UI components, tokens, and base styles |

### Private workspace packages

These packages are for use through this pnpm workspace. They are not published to
npm and must not use registry installation or publication instructions.

| Package                      | Directory                      | Purpose                                     |
| ---------------------------- | ------------------------------ | ------------------------------------------- |
| `@ofsdk/file-system`         | `packages/file-system`         | Browser file system over OPFS and IndexedDB |
| `@ofsdk/kv`                  | `packages/kv`                  | Key-value storage over IndexedDB            |
| `@ofsdk/net`                 | `packages/net`                 | Browser mesh networking                     |
| `@ofsdk/sdk`                 | `packages/sdk`                 | Authenticated browser Storage access        |
| `@ofsdk/signaling-client`    | `packages/signaling-client`    | Signaling room WebSocket client             |
| `@ofsdk/storage-sync-client` | `packages/storage-sync-client` | Storage SQL sync WebSocket transport        |

## Local development

Run these commands from the repository root. They require only this checkout.

```sh
pnpm install --frozen-lockfile
```

The full build requires `wasm-pack` and the `wasm32-unknown-unknown` Rust target.
It generates WASM bindings before compiling their TypeScript wrappers.

```sh
# Build package and service workspaces and their dependencies.
pnpm packages:build

# Install the browser used by the SQL tests on the first test run.
pnpm --filter @ofsdk/sql exec playwright install chromium

# Run tests for packages that define a test script.
pnpm --filter "./packages/*" run test

# Build or test one package.
pnpm --filter '@ofsdk/sdk...' run build
pnpm --filter @ofsdk/sdk test
```

## Related documentation

- [Persistence synchronization levels and recipes](../docs/persistence-sync.md)

- [Rust database crates](../db/README.md)
- [Rust file system crate](../fs/README.md)
- [Rust mesh networking crate](../net/README.md)
- [Project goals](../docs/goal.md)
- [System tests](../tests/system/README.md)

## Browser persistence handles

SQL and KV databases, clients and transactions, and File System handles use
`close(): void`. It is safe to call it more than once. It rejects new operations
on that handle and releases it after pending WASM calls settle. It does not
cancel a call or wait for it. Stop or settle caller-owned sync transports before
reopening a closed File System root.

Close databases and independently acquired clients separately. Closing one does
not close its clients, clones, or transactions. On a transaction, `close()`
discards uncommitted work. An admitted `commit()` or `rollback()` consumes the
transaction, even if the call rejects.

SQL and KV `withDeadline(milliseconds)` take a positive `bigint` that fits in
an unsigned 64-bit integer. KV expiry timestamps still take `number` values.
Browser qualification is Chromium only; this does not change the support matrix.
