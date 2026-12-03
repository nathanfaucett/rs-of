import { Database } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
import { SyncError } from "@ofsdk/storage-sync-client";
import type { SqlSyncDestination, VerifiedSqlSyncContext } from "./sql-binding";
import { pendingKey, requireNoPendingMerge } from "./sql-pending";
import { createSqlResourceSync } from "./sql-sync-lifecycle";

type RestoreStorage = Pick<StorageClient, "findSqlDatabaseByCreationKey" | "getStorageToken">;

export interface SqlRestoreApproval {
  readonly destination: Readonly<SqlSyncDestination & { name: string | null | undefined }>;
  approve(database: Database, signal?: AbortSignal): Promise<void>;
}

async function requirePristine(database: Database) {
  if (!(await database.initialRestoreIsEligible()))
    throw new SyncError(
      "destination-has-history",
      "Merge required: this browser has local history. No data was replaced."
    );
}

/** Capture one verified context and creation key. Review only reads the Catalog. */
export function createSqlRestore(
  context: VerifiedSqlSyncContext,
  storageAccess: RestoreStorage,
  {
    creationKey,
    databaseName,
    validate,
  }: {
    creationKey: string;
    databaseName: string;
    /** Inspect the private restored history before it can be saved locally. */
    validate?: (staged: Database) => Promise<unknown>;
  }
) {
  const { issuer, storage, application, subject, checkActive } = context;
  const source = { issuer, storage, application, subject };
  const key = pendingKey(databaseName, context, creationKey);
  const replicaLock = `${databaseName}:storage-binding`;

  function requireActive(signal?: AbortSignal) {
    if (signal?.aborted || !checkActive())
      throw new SyncError("cancelled", "Sign-in session ended");
  }

  async function find(signal?: AbortSignal) {
    requireActive(signal);
    const resource = await storageAccess.findSqlDatabaseByCreationKey(creationKey, signal);
    requireActive(signal);
    return resource;
  }

  return {
    async review(signal?: AbortSignal): Promise<SqlRestoreApproval | undefined> {
      const resource = await navigator.locks.request(replicaLock, signal ? { signal } : {}, () => {
        requireActive(signal);
        requireNoPendingMerge(key);
        return find(signal);
      });
      if (!resource) return;
      const { id, name } = resource;
      return {
        destination: Object.freeze({ ...source, name }),
        async approve(database: Database, signal = new AbortController().signal): Promise<void> {
          if (database.storageName !== databaseName)
            throw new Error("This authorization is for a different local database.");
          await navigator.locks.request(replicaLock, { signal }, async () => {
            requireActive(signal);
            await requirePristine(database);
            requireNoPendingMerge(key);
            if ((await find(signal))?.id !== id)
              throw new Error("The remote Resource changed. Find it again before restoring.");

            const canApply = () => !signal.aborted && checkActive();
            const restoreMarker = new TextEncoder().encode("of:sql:restored");
            const stage = await Database.inMemory();
            const sync = createSqlResourceSync(
              stage,
              {
                storeId: id,
                replicaId: crypto.randomUUID(),
                creationEpoch: 0n,
                schemaFingerprint: new Uint8Array(32),
              },
              {
                mode: "first-restore",
                localTag: restoreMarker,
                storageApiUrl: storage,
                checkActive: canApply,
                tokenProvider: (attempt) =>
                  storageAccess.getStorageToken("storage:sync", ["read"], attempt),
              }
            );
            const cancel = () => void sync.close();
            signal.addEventListener("abort", cancel, { once: true });
            try {
              // Use a known-empty revision, not a local snapshot that might already contain writes.
              const empty = await stage.historyRevision();
              requireActive(signal);
              await sync.sync();
              const restored = await stage.historyRevision();
              requireActive(signal);
              await validate?.(stage);
              requireActive(signal);
              try {
                await database.publishLocalHistory(stage, empty, restored, undefined, canApply);
              } catch (cause) {
                requireActive(signal);
                await requirePristine(database);
                throw cause;
              }
            } finally {
              signal.removeEventListener("abort", cancel);
              await sync.close();
              stage.close();
            }
          });
        },
      };
    },
  };
}
