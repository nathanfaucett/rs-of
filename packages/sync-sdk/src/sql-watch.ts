import type { Database } from "@ofsdk/sql";
import type { VerifiedSqlSyncContext } from "./sql-binding";
import { sqlSyncError, wasCancelled } from "./sql-error";
import {
  createSqlNamedSync,
  type NamedSqlSyncStorage,
  type SqlResourceSyncStatus,
} from "./sql-established-sync";
import type { SqlResourceSync } from "./sql-sync-lifecycle";
import { listenForSqlWake } from "./sql-wake";

export type SqlNamedSyncStatus = SqlResourceSyncStatus | { status: "idle" | "connecting" };

/** Watch a named database for one verified session without taking ownership of the database. */
export function watchSqlNamedSync(
  database: Database,
  context: VerifiedSqlSyncContext,
  storage: NamedSqlSyncStorage,
  {
    signal,
    onStatus,
    onLocalChange,
    ...options
  }: Omit<Parameters<typeof createSqlNamedSync>[3], "onStatus"> & {
    onStatus?: (state: SqlNamedSyncStatus) => void;
    onLocalChange?: () => void;
  }
): { close(): Promise<void> } {
  const controller = new AbortController();
  const active = () => !controller.signal.aborted && context.checkActive();
  let sync: SqlResourceSync | undefined;
  let running: Promise<void> | undefined;
  let pending = false;

  function report(state: SqlNamedSyncStatus) {
    if (active()) onStatus?.(state);
  }

  async function connect() {
    try {
      while (pending && !sync && active()) {
        pending = false;
        try {
          report({ status: "connecting" });
          ({ sync } = await createSqlNamedSync(database, context, storage, {
            ...options,
            signal: controller.signal,
            onStatus: report,
          }));
          if (!sync && !pending) report({ status: "idle" });
        } catch (cause) {
          if (!wasCancelled(cause)) report({ status: "error", error: sqlSyncError(cause) });
        }
      }
    } finally {
      running = undefined;
    }
  }

  function wake() {
    // Once attached, the Resource lifecycle handles commit and browser wake-ups.
    if (sync || !active()) return;
    pending = true;
    running ??= Promise.resolve().then(connect);
  }

  if (signal?.aborted) return { close: async () => {} };

  const unsubscribe = database.onCommit(() => {
    wake();
    if (active()) onLocalChange?.();
  });
  const unlisten = listenForSqlWake(wake);
  signal?.addEventListener("abort", cancel, { once: true });
  wake();

  function cancel() {
    void close();
  }

  async function close() {
    if (!controller.signal.aborted) {
      controller.abort();
      unsubscribe();
      unlisten();
      signal?.removeEventListener("abort", cancel);
    }
    await running?.catch(() => {});
    await sync?.close();
  }

  return { close };
}
