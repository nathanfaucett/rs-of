# TypeScript workspace packages

Use these packages to build apps from this checkout. Follow [Development](../README.md#development) for tools, install, and preparation.

| Need                        | Entry point                                                                                                                                                |
| --------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Local data                  | [SQL](sql/README.md), [KV](kv/README.md), [File System](file-system/README.md)                                                                             |
| Offline apps and sync       | [Application SDK](sdk/README.md) and its [first app guide](sdk/offline-app.md)                                                                             |
| Signed-in sync              | [Storage client](storage-client/README.md), [Storage SQL transport](storage-sync-client/README.md), [Storage collections](storage-db-collection/README.md) |
| Identity and administration | [OIDC](oidc-client/README.md), [IdP](idp-client/README.md), [Management](management-client/README.md), [Device](device-client/README.md)                   |
| Peer transport              | [Signaling](signaling-client/README.md), [Browser networking](net/README.md)                                                                               |
| App integration             | [UI](ui/README.md), [Svelte utilities](svelte-headless/README.md), [Native fetch](native-fetch/README.md)                                                  |

Follow the [SQL example](sql/example/README.md) to try browser persistence. The [persistence guide](../docs/persistence-sync.md) helps you choose a sync interface.

Use workspace dependencies for local development. A package manifest determines whether a package is private. It does not establish npm availability.

## Browser persistence handles

Databases, File Systems, clients, and transactions use
`close(): void`. It is safe to call it more than once. It rejects new operations
on that handle and releases it after pending WASM calls settle. It does not
cancel a call or wait for it. Stop or settle caller-owned sync transports before
reopening a closed File System root.

Close databases and independently acquired clients separately. Closing one does
not close its clients, clones, or transactions. A File System is different: its
`close()` also closes its clients, transactions, and sync attachments, because
one owner holds the root. Closing a File Client affects only that client;
its transactions stay open. On a transaction, `close()`
discards uncommitted work. An admitted `commit()` or `rollback()` consumes the
transaction, even if the call rejects.

SQL, KV, and File System `withDeadline(milliseconds)` take a positive `bigint` that fits in
an unsigned 64-bit integer. KV expiry timestamps still take `number` values.
Browser qualification is Chromium only; this does not change the support matrix.
