import type { Database, HistoryRecord, SqlPublication, SqlReplicaPeer } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
import { type AttachOptions, SyncClient, SyncError } from "@ofsdk/storage-sync-client";
import type { StorageFreshness } from "./storage-freshness.js";

import { syncFailure, waitForSyncRetry } from "./sync-retry.js";

export type SqlNamedSyncStatus =
  { status: "connecting" | "idle" | "syncing" | "synced" } | { status: "error"; error: Error };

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
  ): Promise<{ result: T; attempt: AbortSignal }> {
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
      const result = await attach(client, {
        identity: {
          storeId: id,
          replicaId: crypto.randomUUID(),
          creationEpoch: 0n,
          schemaFingerprint: new Uint8Array(32),
        },
        signal: attempt,
        checkActive: active,
      });
      return { result, attempt };
    } catch (cause) {
      attempt.throwIfAborted();
      if (cause instanceof SyncError && cause.code === "auth") cachedTokens.delete(readOnly);
      if (tokenFailure && cause instanceof SyncError && cause.code !== "cancelled")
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
    async open(id, intent, publication, checkpoint) {
      const { result, attempt } = await connect(id, intent === "pull", async (client, options) => {
        const session = await (async () => {
          switch (intent) {
            case "pull": {
              const session = await client.attachRevisionedPull({
                ...options,
                since: checkpoint?.since,
              });
              return {
                session,
                receipt: async () => {
                  const { revision, watermark } = await session.waitForSnapshot();
                  return { revision, cursor: watermark };
                },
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
          send: (frame: Uint8Array) => session.session.send(frame),
          receive: () => session.session.receive(),
          close: () => session.session.close(),
          failure: () => session.session.failure,
          receipt: session.receipt,
        };
      });
      return {
        ...result,
        send(frame) {
          attempt.throwIfAborted();
          result.send(frame);
        },
        async receive() {
          try {
            return await result.receive();
          } catch (cause) {
            attempt.throwIfAborted();
            throw cause;
          }
        },
        failure: () => (attempt.aborted ? attempt.reason : result.failure()),
        async receipt() {
          try {
            return await result.receipt();
          } catch (cause) {
            attempt.throwIfAborted();
            throw cause;
          }
        },
      };
    },
    async resolve(id, publication: SqlPublication) {
      const { result } = await connect(id, false, (client, options) =>
        client.resolvePublication({ ...options, publication })
      );
      return result;
    },
  };
}

export function watchSqlSync(
  database: Database,
  peer: SqlReplicaPeer,
  options: {
    freshness: StorageFreshness;
    storage: Pick<StorageClient, "checkSqlChanges">;
    scope: string;
    login: string;
    records: readonly HistoryRecord[];
    migrate?: (remote: Database) => Promise<unknown>;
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
  let retryOnWake = false;
  let watermark: string | undefined;
  let running: Promise<void> | undefined;
  let closed = false;
  let retries = 0;
  const active = () => !retrySignal.aborted && peer.active();
  const report = (status: SqlNamedSyncStatus) => {
    if (active()) onStatus(status);
  };

  async function drain() {
    try {
      while (pending && active()) {
        pending = false;
        retryOnWake = false;
        try {
          const first = established === undefined;
          report({ status: first ? "connecting" : "syncing" });
          let sampled = false;
          let before: string | undefined;
          let published: string | undefined;
          established = await database.syncReplica(
            {
              ...peer,
              async open(id, intent, publication, checkpoint) {
                if (!sampled) {
                  sampled = true;
                  try {
                    before = (
                      await options.storage.checkSqlChanges(
                        [id],
                        AbortSignal.any([retrySignal, AbortSignal.timeout(15_000)])
                      )
                    )[id];
                  } catch {
                    // The exchange performs its own authorization. Keep the previous watermark.
                    before = watermark;
                  }
                }
                const session = await peer.open(id, intent, publication, checkpoint);
                if (intent === "pull") return session;
                return {
                  ...session,
                  async receipt() {
                    const receipt = await session.receipt();
                    if (typeof receipt === "string") published = receipt;
                    return receipt;
                  },
                };
              },
            },
            {
              ...options,
              established,
            }
          );
          // An upload reports the watermark it produced, so it is not fetched back.
          watermark = published ?? before;
          retries = 0;
          if (first || !pending) report({ status: established ? "synced" : "idle" });
        } catch (cause) {
          const conflict = cause instanceof Error && "kind" in cause && cause.kind === "conflict";
          const kind = conflict ? "transient" : syncFailure(cause);
          const wait =
            kind === "transient" && active() ? waitForSyncRetry(retries++, retrySignal) : undefined;
          // Another sync changed the data first. The retry includes that change.
          if (!conflict || wait === undefined) {
            report({
              status: "error",
              error:
                cause instanceof Error ? cause : new Error("SQL synchronization failed", { cause }),
            });
          }
          if (kind === "access") {
            stop();
            break;
          }
          if (wait === undefined) {
            retryOnWake = kind === "transient";
            pending = false;
            retries = 0;
            break;
          }
          await wait;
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

  function check() {
    if (!active() || document?.visibilityState === "hidden") return;
    if (!established || retryOnWake) wake();
    else options.freshness.check();
  }

  const unsubscribe = database.onLocalCommit(wake);
  const unwatch = options.freshness.watch({
    kind: "sql",
    storage: options.storage,
    id: () => (active() && !running ? established : undefined),
    changed(revision) {
      // An answer also shows that an outage ended. It can have left local work unsent.
      if (retryOnWake || revision !== watermark) wake();
    },
    denied(error) {
      report({ status: "error", error });
      stop();
    },
  });
  for (const event of events) globalThis.addEventListener?.(event, check);
  document?.addEventListener("visibilitychange", check);
  signal.addEventListener("abort", stop, { once: true });
  if (signal.aborted) stop();
  else wake();

  function stop() {
    if (closed) return;
    closed = true;
    lifetime.abort();
    unsubscribe();
    unwatch();
    for (const event of events) globalThis.removeEventListener?.(event, check);
    document?.removeEventListener("visibilitychange", check);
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
