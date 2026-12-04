import type { Database, HistoryRecord } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
import { type StoreIdentity, SyncError } from "@ofsdk/storage-sync-client";
import type { VerifiedSqlSyncContext } from "./sql-binding";
import { sqlSyncError, wasCancelled } from "./sql-error";
import { createSqlFirstUpload } from "./sql-first-upload";

import { createSqlMerge } from "./sql-merge";
import { pendingKey, requireNoPendingMerge } from "./sql-pending";
import { createSqlRestore } from "./sql-restore";
import {
  createSqlResourceSync,
  type SqlResourceSync,
  type SqlResourceSyncOptions,
} from "./sql-sync-lifecycle";
import { listenForSqlWake } from "./sql-wake";

/** Resolve the named Resource in the current namespace, then start exchange. */
export async function activateSqlSync(
  database: Database,
  context: VerifiedSqlSyncContext,
  storageAccess: Pick<StorageClient, "findSqlDatabaseByCreationKey" | "getStorageToken">,
  {
    creationKey,
    signal,
    onStatus,
  }: {
    creationKey: string;
    signal?: AbortSignal;
    onStatus?: (state: SqlResourceSyncStatus) => void;
  }
): Promise<SqlResourceSync> {
  const { storage, checkActive } = context;
  const databaseName = database.storageName;
  const recoveryKey =
    databaseName === undefined ? undefined : pendingKey(databaseName, context, creationKey);
  const requireActive = () => {
    if (signal?.aborted || !checkActive())
      throw new SyncError("cancelled", "Sign-in session ended");
  };
  requireActive();
  const resource = await storageAccess.findSqlDatabaseByCreationKey(creationKey, signal);
  requireActive();
  if (!resource)
    throw new Error("No Storage database exists for this name in the current namespace.");

  return startExchange(
    database,
    {
      storeId: resource.id,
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
    },
    databaseName !== undefined && recoveryKey !== undefined
      ? { databaseName, recoveryKey }
      : undefined
  );
}

export type SqlResourceSyncStatus =
  | { status: "syncing" | "synced" }
  | { status: "error"; error: Error };

/**
 * Start commit-driven exchange for a Resource resolved from the current session.
 * The caller owns the database and must close sync on teardown or a session change.
 */
type EstablishedOptions = Omit<SqlResourceSyncOptions, "mode"> & {
  onStatus?(state: SqlResourceSyncStatus): void;
  signal?: AbortSignal;
};

export function startSqlResourceSync(
  database: Database,
  identity: StoreIdentity,
  options: EstablishedOptions
): SqlResourceSync {
  return startExchange(database, identity, options);
}

function startExchange(
  database: Database,
  identity: StoreIdentity,
  options: EstablishedOptions,
  binding?: { databaseName: string; recoveryKey: string }
): SqlResourceSync {
  const exchange = createSqlResourceSync(database, identity, {
    ...options,
    mode: "established",
  });
  const { onStatus, signal } = options;
  const active = () => !closed && !signal?.aborted && (options.checkActive?.() ?? true);
  const report = (state: SqlResourceSyncStatus) => {
    if (active()) onStatus?.(state);
  };
  const controller = new AbortController();
  let closed = false;
  let pending = false;
  let running: Promise<void> | undefined;

  async function drain() {
    try {
      while (pending && !closed) {
        pending = false;
        report({ status: "syncing" });
        if (closed) break;
        try {
          controller.signal.throwIfAborted();
          if (binding) {
            await requireNoPendingMerge(binding.databaseName, binding.recoveryKey);
            controller.signal.throwIfAborted();
          }
          await exchange.sync();
          if (!closed && !pending) report({ status: "synced" });
        } catch (cause) {
          if (!wasCancelled(cause)) report({ status: "error", error: sqlSyncError(cause) });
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
  const unlisten = listenForSqlWake(wake);
  function cancel() {
    void close();
  }
  async function close() {
    if (!closed) {
      closed = true;
      controller.abort(new SyncError("cancelled", "Sync lifecycle closed"));
      unsubscribe();
      unlisten();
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

export type NamedSqlSyncStorage = Pick<
  StorageClient,
  "findSqlDatabaseByCreationKey" | "ensureDatabase" | "getStorageToken"
>;

export async function createSqlNamedSync(
  database: Database,
  context: VerifiedSqlSyncContext,
  storage: NamedSqlSyncStorage,
  {
    creationKey,
    databaseName,
    name,
    records,
    validate,
    signal,
    onStatus,
  }: {
    creationKey: string;
    databaseName: string;
    name: string;
    records: readonly HistoryRecord[];
    validate: (stage: Database) => Promise<unknown>;
    signal?: AbortSignal;
    onStatus?: (state: SqlResourceSyncStatus) => void;
  }
): Promise<{ sync?: SqlResourceSync; restored: boolean }> {
  const active = () => {
    if (signal?.aborted || !context.checkActive())
      throw new SyncError("cancelled", "Sign-in session ended");
  };
  active();
  const options = { creationKey, databaseName, validate };
  const upload = createSqlFirstUpload(context, storage, {
    ...options,
    name,
    allowExisting: true,
  });
  const merge = createSqlMerge(context, storage, { ...options, records });
  const pending = await merge.pending();
  let restored = false;

  if (pending) {
    await merge.retry(database, signal);
    restored = true;
  } else if (await database.initialRestoreIsEligible()) {
    const restore = await createSqlRestore(context, storage, options).review(signal);
    if (!restore) return { restored: false };
    await restore.approve(database, signal);
    restored = true;
  } else {
    const candidate = await merge.review(database, signal);
    if (candidate) {
      try {
        await candidate.approve(database, signal);
        restored = true;
      } finally {
        candidate.decline();
      }
    } else {
      await upload.approve(database, signal);
    }
  }

  active();
  const sync = await activateSqlSync(database, context, storage, {
    creationKey,
    ...(signal && { signal }),
    ...(onStatus && { onStatus }),
  });
  return { sync, restored };
}
