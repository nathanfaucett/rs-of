# Choose a persistence synchronization level

This guide describes current behavior. Start at the highest level that fits your use case. An app can work offline without attaching sync. For a new app, use `createOfflineApp` and `syncDevices` as in [Build an offline-first app](../packages/sdk/offline-app.md). They cover direct sync between paired devices. Use the lower levels in this guide for signed-in Storage or for your own transport.

| Level              | Responsibility                                                                                                                                                                                              | Entry point                                                                                                                      |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| Rust facade        | Validates history, stages changes, and applies complete batches atomically. A failed session can leave earlier batches committed.                                                                           | [SQL or KV Database](../db/README.md), or the [File System facade](../fs/README.md).                                             |
| TypeScript wrapper | Runs the Rust owner session through WASM over caller-supplied byte frames. It does not discover peers or retry.                                                                                             | SQL or KV `synchronizeHistory`, or File System `attach` and `exchangeMetadata`.                                                  |
| SDK                | Provides approved direct-peer transport, or obtains scoped Storage authorization and handles transport, scheduling, and publication receipts for named SQL sync. It does not interpret application records. | [Direct peer transport](../packages/sdk/direct-peer-transport.md) or [named SQL sync](../packages/sdk/README.md#named-sql-sync). |
| Application        | Owns the data format, domain validation, consent, and when to start, wake, or stop sync. It chooses the local store and refreshes its views.                                                                | Use the bootstrap pattern below.                                                                                                 |

Transport, peer selection, admission, and scheduling are caller-owned at each boundary, not decisions of the persistence protocol. A caller can delegate mechanics to the SDK: the app supplies the scope and approvals for direct sync, or chooses signed-in Storage and the local handle. The SDK enforces peer approval or obtains scoped access; Storage still authorizes Resource access. Neither path selects native Devices for replication.

A local SQL commit subscription can see incoming history **after local apply**. It does not see remote-only writes or writes from another browser tab. Do not use it as a remote wakeup or a durable event stream. Named SQL sync runs at attachment and wakes on local commits, reconnect, focus, page show, and return to a visible tab. A remote write alone does not trigger a round. With a one-shot exchange, arrange another round when your application needs fresh data.

## Exchange SQL history between two bound peers

Use these three entry points for the same bidirectional SQL history exchange between compatible, already-bound replicas. Run one initiator and one responder concurrently. Admit the peer and agree on the store before sending history. Do not use this bare exchange for unbound vault restore or application-validated publication.

**Rust facade.** Enable `validated-history` in `ofdb-sql`. On each side, `transport` implements `ofdb_sql::history::SyncTransport` with ordered, bounded byte frames. Use the complementary `SyncRole::Responder` at the other end. The caller owns transport cleanup and `check_admission`, which returns `Result<(), String>` and must reject if the attempt is no longer permitted.

```rust
use ofdb_sql::history::{SessionConfig, SyncRole};

let result = database
    .history_session()
    .exchange(
        &mut transport,
        &SessionConfig::default(),
        SyncRole::Initiator,
        || core::future::ready(check_admission()),
    )
    .await?;
```

**TypeScript wrapper.** Pass the same kind of byte-frame channel as a `SyncTransport`: `send`, `receive`, and a synchronous `canApply` admission check. Bound frames and queues before buffering. Use `"responder"` on the other end. Free the returned `SqlHistoryResult` after use. Close the caller-owned channel when the round ends.

```ts
const result = await database.synchronizeHistory(transport, "initiator");
result.free();
```

**SDK direct transport.** Let the SDK supply that transport and its admission guard. Register `acceptPeerTransport(options)` on the responder before the initiator calls `openPeerTransport(options)`. Each side supplies its local identity and approvals, the expected remote peer, and the same scope. After the connection opens, use its negotiated role. This still runs the wrapper's history exchange, not a Storage session.

```ts
import { openPeerTransport } from "@ofsdk/sdk";

const connection = await openPeerTransport(options);
try {
  const result = await database.synchronizeHistory(connection, connection.role);
  result.free();
} finally {
  connection.close();
}
```

Use a fresh channel for another round. Lost admission prevents later guarded applies; it does not undo a committed batch. KV uses the same wrapper role and transport shape. File System metadata uses `attachment.exchangeMetadata(connection, connection.role)` on `await fileSystem.attach(peerId)`; file bytes transfer separately. See [bound SQL and KV cost and capacity](../db/design.md#bound-sql-and-kv-cost-and-capacity) for measured sizes and protocol limits.

## Bootstrap an application store

1. **Open locally first.** Use a stable name with `Database.open(name)`, independent of sign-in and service discovery. Logger and Password Manager keep their schemas in numbered SQL files. See [application migrations](../packages/sql/README.md#explicit-application-migrations). Logger runs them with `client.migrate` at startup. Password Manager leaves an unused store pristine for restore. Its first write runs the files with `transaction.migrate` and commits schema and data together. It runs `client.migrate` when it opens any other store. Do not create empty schema history first if you need pristine restore.
2. **Validate in the app.** Decode records at the query boundary and check domain constraints. Pass the app's history record policy and staged-database validator to named SQL sync. List each synchronized table in the policy, including `_ofdb_migrations` if the app runs migrations. The Logger and Password Manager validators call `client.migrate` on the stage, so a stage that ran different SQL for a version fails. Pass a `migrate` callback that runs the same files. If the schema of a peer differs, sync runs the callback on a private copy of that history before it makes the stage. A validator must not change the stage. Each app uses its own validators; protocol validation does not replace them.
3. **Subscribe and read.** Subscribe with `database.onCommit` and perform an initial local read. On notification, read again rather than treating the callback as a row event. Logger wraps this in `onChange`; Password Manager refreshes its vault view after local commits. Unsubscribe when the view retires.
4. **Attach after sign-in and consent.** Use the open persistent handle for `sdk.attachSqlDatabase({ database, records, migrate, validate })`. The SDK resolves a creation key in the verified User/Application namespace. The key defaults to the local storage name. For an existing Resource, supply its `resourceId` instead. See [named SQL sync](../packages/sdk/README.md#named-sql-sync). The SDK supplies authorized sessions and receipts. SQL owns staging, guarded publication, and reconciliation. For account-free sync, use the separate approved [direct-peer path](../packages/sdk/direct-peer-transport.md); do not replace app-specific restore or validation with the bare exchange above.
5. **Stop before closing.** Await the attachment's `detach()` before closing the database. Sign-out or login replacement retires the attachment; it does not delete the local store. The File System attachment is the same shape: `sdk.attachFileSystem({ fileSystem, onSync })` runs its own first exchange and wakes on local writes through `FileSystem.onMetadataChange`, and `watchFileSystemSync` does the same for approved direct peers. `onSync` refreshes image reads; no application wake call is needed.

The following example opens the paired stores for a workspace. Call
`startSync` only after sign-in and consent. Keep the local names mapped to the
same User, Application, and Resources when you reopen them. Supply your app's
schema and validation before sharing its records.

```ts
import { FileSystem } from "@ofsdk/file-system";
import type { ApplicationSdk } from "@ofsdk/sdk";
import { Database } from "@ofsdk/sql";

async function openWorkspace(
  sdk: ApplicationSdk,
  localName: string,
  peerId: string,
  readLocal: (database: Database, files: FileSystem) => void,
  report: (part: "images", status: string) => void
) {
  const database = await Database.open(localName);
  const files = await FileSystem.open(`${localName}-images`, { peerId });
  const refresh = () => readLocal(database, files);
  const unsubscribe = database.onCommit(refresh);
  refresh();

  async function startSync() {
    const records = sdk.attachSqlDatabase({ database, creationKey: "records" });
    try {
      const images = sdk.attachFileSystem({
        fileSystem: files,
        name: "images",
        onStatus: ({ status }) => report("images", status),
        onSync: refresh,
      });
      return async () => {
        await Promise.all([records.detach(), images.detach()]);
      };
    } catch (error) {
      await records.detach();
      throw error;
    }
  }

  function close() {
    unsubscribe();
    files.close();
    database.close();
  }

  return { startSync, close };
}
```

Configure the SDK's `onSyncStatus` when you create it to observe record sync.
Await `startSync()` to get the stop function. Then await that function before calling
`close`.

See [Logger](../apps/logger/README.md) and [Password Manager](../apps/password-manager/README.md) for the reference workflows.
