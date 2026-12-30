# Storage Client

The package contains the existing WebSocket client and a generated REST owner client under `src/generated`. `ResourcesResidencyApi`, `StorageOwnerConfiguration`, and `ResidencyMode` expose authorized whole-filesystem Full/Passthrough controls. They do not grant access or establish content/cleanup readiness.

Use the built workspace package from this checkout.

## List SQL Resources

Build with `pnpm --filter @ofsdk/storage-client build` from the repository root. Run this in a workspace app after sign-in on a local Installation. Supply the verified IdP and Storage bases, the OAuth Client ID, and a function that returns the current User token.

```ts
import { StorageClient, type StorageClientOptions } from "@ofsdk/storage-client";

export async function listSqlResources(options: StorageClientOptions) {
  const storage = new StorageClient(options);
  return storage.listDatabases();
}
```

The result is the catalog visible to this User and Application. It can be empty. This request opens no persistent socket. See [Storage OpenAPI](../../openapi/storage.json) for authorization and response schemas.

## Authenticated application SQL

The handwritten `StorageClient` exposes explicit `ensureDatabase(request, signal?)`,
`createDatabase(name?, signal?)`, `listDatabases(signal?)`, `getDatabase(id, signal?)`,
`deleteDatabase(id, signal?)` and `executeSql(id, request, actions, signal?)`.
They use generated owner requests and exchange the current User token for
`storage:databases` with exact requested actions. Filesystem calls retain their
`storage:filesystems` exchange. SQL uses Authorization headers, never socket/query
tokens. Service-base prefixes are retained and AbortSignals reach both requests.
`DatabaseOperationError.status` reports HTTP failure without owner response bodies.
There are no resource defaults, implicit creation, schemas, mutation retries or
Device selection in this package. The SDK adds captured-session lifecycle guards.

Public wire types (`EnsureDatabaseRequest`, `ResourceSummary`, `ResourceDetail`, `SqlRequest`,
`SqlStatement`, `SqlValue`, `SqlResult` via generated exports, and `SqlResponse`)
are generated from `openapi/storage.json`, alongside the Rust Storage owner client.
Tagged integers are decimal strings, preserving i64 values beyond JS safe integers;
serialized records can use text. A batch succeeds completely or fails without a
partial snapshot. Timeouts/cancellation after sending do not prove rollback.
See the [exact server contract](../../services/storage-service/docs/api.md)
and [SDK SQL usage](../sdk/README.md#explicit-sql-capability).

## Remote file operations and replication

Use `listFileSystems`, `createFileSystem`, or `ensureFileSystem` for catalog
operations. Use `openSocket` with the Resource ID to read and write files on
Storage. This socket does not replicate a local `@ofsdk/file-system` filesystem.
KV catalog operations do not open a content or sync session; use `@ofsdk/kv`
for local KV operations.

For offline-first File System replication use [`ApplicationSdk.attachFileSystem`](../sdk/README.md#signed-in-file-system-sync), not the remote file operations socket. Browser SQL replication uses a separate WebSocket protocol and the
[`ApplicationSdk.attachSqlDatabase`](../sdk/README.md#named-sql-sync) lifecycle. See the
[Storage sync architecture](../../services/storage-service/docs/sync-architecture.md).

## Regenerate and check

Regenerate the Storage contract and both owner clients from the repository root:

```sh
pnpm openapi:export
pnpm openapi storage
```

Build with `pnpm build` and test with `pnpm test` in this package.
