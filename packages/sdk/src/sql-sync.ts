import type { Database, HistoryRecord, SqlPublication, SqlReplicaPeer } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
import { type AttachOptions, SyncClient, SyncError } from "@ofsdk/storage-sync-client";

export type SqlNamedSyncStatus =
  | { status: "connecting" | "idle" | "syncing" | "synced" }
  | { status: "error"; error: Error };

export function storageSqlPeer(
  storage: StorageClient,
  url: string,
  name: string,
  signal: AbortSignal,
  active: () => boolean,
  resourceId?: string
): SqlReplicaPeer {
  const cachedTokens = new Map<boolean, { value: string; expiresAt: number }>();

  async function connect<T>(
    id: string,
    readOnly: boolean,
    attach: (client: SyncClient, options: Omit<AttachOptions, "direction">) => Promise<T>
  ): Promise<T> {
    const attempt = AbortSignal.any([signal, AbortSignal.timeout(135_000)]);
    let tokenFailure: { cause: unknown } | undefined;
    const client = new SyncClient({
      storageApiUrl: url,
      async tokenProvider(tokenSignal) {
        try {
          if (!active()) throw new Error("SQL attachment is no longer active");
          let token = cachedTokens.get(readOnly);
          if (!token || token.expiresAt <= Date.now()) {
            const value = await storage.getRetainedSqlSyncToken(
              readOnly ? ["read"] : ["read", "write"],
              tokenSignal
            );
            token = { value, expiresAt: Date.now() + 30_000 };
            cachedTokens.set(readOnly, token);
          }
          if (!active()) throw new Error("SQL attachment is no longer active");
          return token.value;
        } catch (cause) {
          cachedTokens.delete(readOnly);
          tokenFailure = { cause };
          throw cause;
        }
      },
    });
    try {
      return await attach(client, {
        identity: {
          storeId: id,
          replicaId: crypto.randomUUID(),
          creationEpoch: 0n,
          schemaFingerprint: new Uint8Array(32),
        },
        signal: attempt,
        checkActive: active,
      });
    } catch (cause) {
      if (cause instanceof SyncError && cause.code === "auth") cachedTokens.delete(readOnly);
      if (tokenFailure && cause instanceof SyncError && cause.code === "auth")
        throw tokenFailure.cause;
      throw cause;
    }
  }

  return {
    active,
    async locate(create) {
      if (resourceId !== undefined) return resourceId;
      const existing = await storage.findSqlDatabaseByCreationKey(name, signal);
      if (existing || !create) return existing?.id;
      return (await storage.ensureDatabase({ creationKey: name, name }, signal)).id;
    },
    open(id, intent, publication) {
      return connect(id, intent === "pull", async (client, options) => {
        const session = await (async () => {
          switch (intent) {
            case "sync": {
              const session = await client.attach({
                ...options,
                direction: "Bidirectional",
              });
              return { session, receipt: async () => {} };
            }
            case "pull": {
              const session = await client.attachRevisionedPull(options);
              return {
                session,
                receipt: () => session.waitForSnapshotRevision(),
              };
            }
            case "upload": {
              const session = await client.attachFirstUpload(options);
              return { session, receipt: () => session.waitForPublish() };
            }
            case "publish": {
              if (!publication) throw new Error("Missing SQL publication tuple");
              const session = await client.attachComparePublish({
                ...options,
                publication,
              });
              return { session, receipt: () => session.waitForPublish() };
            }
          }
        })();
        return {
          send: (frame) => session.session.send(frame),
          receive: () => session.session.receive(),
          close: () => session.session.close(),
          failure: () => session.session.failure,
          receipt: session.receipt,
        };
      });
    },
    resolve(id, publication: SqlPublication) {
      return connect(id, false, (client, options) =>
        client.resolvePublication({ ...options, publication })
      );
    },
  };
}

export function watchSqlSync(
  database: Database,
  peer: SqlReplicaPeer,
  options: {
    scope: string;
    login: string;
    records: readonly HistoryRecord[];
    validate: (stage: Database) => Promise<unknown>;
    signal: AbortSignal;
    onStatus: (status: SqlNamedSyncStatus) => void;
  }
): { close(): Promise<void>; sync(): void } {
  const { signal, onStatus } = options;
  const events = ["online", "focus", "pageshow"];
  const document = globalThis.document;
  const lifetime = new AbortController();
  const retrySignal = AbortSignal.any([signal, lifetime.signal]);
  let established: string | undefined;
  let pending = false;
  let running: Promise<void> | undefined;
  let closed = false;
  let retries = 0;
  const active = () => !closed && peer.active();
  const report = (status: SqlNamedSyncStatus) => {
    if (active()) onStatus(status);
  };

  async function drain() {
    try {
      while (pending && active()) {
        pending = false;
        try {
          const first = established === undefined;
          report({ status: first ? "connecting" : "syncing" });
          established = await database.syncReplica(peer, {
            ...options,
            established,
          });
          retries = 0;
          if (first || !pending) report({ status: established ? "synced" : "idle" });
        } catch (cause) {
          report({
            status: "error",
            error:
              cause instanceof Error ? cause : new Error("SQL synchronization failed", { cause }),
          });
          if (!active()) continue;
          const delay = Math.min(250 * 2 ** Math.min(retries, 7), 30_000);
          retries++;
          await new Promise<void>((resolve) => {
            const finish = () => {
              clearTimeout(timer);
              retrySignal.removeEventListener("abort", finish);
              resolve();
            };
            const timer = setTimeout(finish, delay * (0.5 + Math.random() * 0.5));
            retrySignal.addEventListener("abort", finish, { once: true });
            if (retrySignal.aborted) finish();
          });
          if (active()) pending = true;
        }
      }
    } finally {
      running = undefined;
    }
  }

  function wake() {
    if (!active()) return;
    pending = true;
    running ??= Promise.resolve().then(drain);
  }

  function visible() {
    if (document.visibilityState === "visible") wake();
  }

  const unsubscribe = database.onCommit(wake);
  for (const event of events) globalThis.addEventListener?.(event, wake);
  document?.addEventListener("visibilitychange", visible);
  signal.addEventListener("abort", stop, { once: true });
  if (signal.aborted) stop();
  else wake();

  function stop() {
    if (closed) return;
    closed = true;
    lifetime.abort();
    unsubscribe();
    for (const event of events) globalThis.removeEventListener?.(event, wake);
    document?.removeEventListener("visibilitychange", visible);
    signal.removeEventListener("abort", stop);
  }

  return {
    sync: wake,
    close() {
      stop();
      return running ?? Promise.resolve();
    },
  };
}
