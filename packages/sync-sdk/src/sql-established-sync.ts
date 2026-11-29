import type { Database } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
import { type StoreIdentity, SyncError } from "@ofsdk/storage-sync-client";
import { readSqlSyncBinding, sqlSyncNamespace, type VerifiedSqlSyncContext } from "./sql-binding";
import { requireNoPendingSqlOperation } from "./sql-pending";
import {
  createSqlResourceSync,
  type SqlResourceSync,
  type SqlResourceSyncOptions,
} from "./sql-sync-lifecycle";

/** Explicitly activate exchange for the current verified binding. The database stays caller-owned. */
export async function activateSqlSync(
  database: Database,
  context: VerifiedSqlSyncContext,
  storageAccess: Pick<StorageClient, "getStorageToken">,
  {
    signal,
    onStatus,
  }: { signal?: AbortSignal; onStatus?: (state: SqlResourceSyncStatus) => void } = {}
): Promise<SqlResourceSync> {
  const { storage, checkActive } = context;
  const namespace = sqlSyncNamespace(context);
  const binding = await readSqlSyncBinding(database);
  if (signal?.aborted || !checkActive()) throw new SyncError("cancelled", "Sign-in session ended");
  if (!binding) throw new Error("This database has no verified Storage binding.");
  if (binding.namespace !== namespace)
    throw new Error("This database is linked to another account or Installation.");

  return startSqlResourceSync(
    database,
    {
      storeId: binding.id,
      replicaId: crypto.randomUUID(),
      creationEpoch: 0n,
      schemaFingerprint: new Uint8Array(32),
    },
    {
      storageApiUrl: storage,
      checkActive,
      ...(signal && { signal }),
      ...(onStatus && { onStatus }),
      tokenProvider: (signal) =>
        storageAccess.getStorageToken("storage:sync", ["read", "write"], signal),
      async runExclusive(run, signal) {
        await navigator.locks.request(
          `${database.storageName}:storage-binding`,
          { signal },
          async () => {
            const current = await readSqlSyncBinding(database);
            if (
              current?.tag.length !== binding.tag.length ||
              !current.tag.every((byte, i) => byte === binding.tag[i])
            )
              throw new Error("The Storage binding changed. Reattach before syncing.");
            if (database.storageName !== undefined)
              requireNoPendingSqlOperation(database.storageName, binding);
            await run();
          }
        );
      },
    }
  );
}

export type SqlResourceSyncStatus =
  | { status: "syncing" | "synced" }
  | { status: "error"; error: Error };

/**
 * Start commit-driven exchange for an explicitly activated, established binding.
 * The caller owns the database and must close sync on detachment or a session change.
 */
export function startSqlResourceSync(
  database: Database,
  identity: StoreIdentity,
  options: Omit<SqlResourceSyncOptions, "mode"> & {
    onStatus?(state: SqlResourceSyncStatus): void;
    signal?: AbortSignal;
    /** Let the owner serialize each exchange with other operations on the same replica. */
    runExclusive?(run: () => Promise<void>, signal: AbortSignal): Promise<void>;
  }
): SqlResourceSync {
  const exchange = createSqlResourceSync(database, identity, {
    ...options,
    mode: "established",
  });
  const { onStatus: report, runExclusive, signal } = options;
  const controller = new AbortController();
  let closed = false;
  let pending = false;
  let running: Promise<void> | undefined;

  async function drain() {
    try {
      while (pending && !closed) {
        pending = false;
        report?.({ status: "syncing" });
        if (closed) break;
        try {
          if (runExclusive)
            await runExclusive(() => {
              controller.signal.throwIfAborted();
              return exchange.sync();
            }, controller.signal);
          else await exchange.sync();
          if (!closed && !pending) report?.({ status: "synced" });
        } catch (cause) {
          if (!closed) {
            const error = cause instanceof Error ? cause : new Error("SQL synchronization failed");
            report?.({ status: "error", error });
          }
          if (!pending) throw cause;
        }
      }
      if (closed) throw new SyncError("cancelled", "Sync lifecycle closed");
    } finally {
      running = undefined;
    }
  }

  function sync() {
    if (closed) return Promise.reject(new SyncError("cancelled", "Sync lifecycle closed"));
    if (running !== undefined) return running;
    pending = true;
    running = Promise.resolve().then(drain);
    return running;
  }

  function wake() {
    pending = true;
    // The SDK reports failure and waits for the next trigger.
    if (running === undefined) void sync().catch(() => {});
  }

  const unsubscribe = database.onCommit(wake);
  globalThis.addEventListener?.("online", wake);
  function cancel() {
    void close();
  }
  async function close() {
    if (!closed) {
      closed = true;
      controller.abort();
      unsubscribe();
      globalThis.removeEventListener?.("online", wake);
      signal?.removeEventListener("abort", cancel);
    }
    await exchange.close();
    await running?.catch(() => {});
  }
  signal?.addEventListener("abort", cancel, { once: true });
  if (signal?.aborted) cancel();
  else wake();
  return { sync, close };
}
