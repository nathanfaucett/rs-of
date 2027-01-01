import type { Database, SqlReplicaPeer } from "@ofsdk/sql";
import type { StorageClient } from "@ofsdk/storage-client";
import { SyncError } from "@ofsdk/storage-sync-client";
import { expect, it, vi } from "vitest";
import { storageSqlPeer, watchSqlSync } from "./sql-sync.js";
import { StorageFreshness } from "./storage-freshness.js";

const tokens = vi.hoisted(() => ({
  pull: vi.fn(),
  upload: vi.fn(),
}));

vi.mock(import("@ofsdk/storage-sync-client"), async (original) => ({
  ...(await original()),
  SyncClient: class {
    constructor(options: { tokenProvider: () => Promise<string> }) {
      this.tokenProvider = options.tokenProvider;
    }

    private tokenProvider: () => Promise<string>;

    async attachRevisionedPull() {
      tokens.pull(await this.tokenProvider());
      return {};
    }

    async attachFirstUpload() {
      tokens.upload(await this.tokenProvider());
      return {};
    }
  } as unknown as typeof import("@ofsdk/storage-sync-client").SyncClient,
}));

it("uses a write token for first upload after a read-only pull", async () => {
  const storage = {
    getRetainedSqlSyncToken: async (actions: string[]) => actions.join(" "),
  } as unknown as StorageClient;
  const peer = storageSqlPeer(
    storage,
    "https://node.example",
    "logger",
    new AbortController().signal,
    () => true
  );

  await peer.open("logger-resource", "pull", undefined, undefined);
  await peer.open("logger-resource", "upload", undefined, undefined);

  expect(tokens.pull).toHaveBeenCalledWith("read");
  expect(tokens.upload).toHaveBeenCalledWith("read write");
});

it.each(["transport", "auth", "protocol", "conflict"] as const)(
  "bounds SQL retries and retires on access denial (%s)",
  async (code) => {
    vi.useFakeTimers();
    const controller = new AbortController();
    const failure =
      code === "conflict"
        ? Object.assign(new Error("destination history revision changed"), { kind: code })
        : new SyncError(code, "SQL round failed");
    const retryable = code === "transport" || code === "conflict";
    const errors: Error[] = [];
    const run = vi.fn().mockRejectedValue(failure);
    const watch = watchSqlSync(
      { syncReplica: run, onLocalCommit: () => () => {} } as unknown as Database,
      { active: () => !controller.signal.aborted } as SqlReplicaPeer,
      {
        freshness: new StorageFreshness(),
        storage: { checkSqlChanges: async () => ({}) },
        scope: "scope",
        login: "login",
        records: [],
        validate: async () => {},
        signal: controller.signal,
        onStatus: (status) => {
          if (status.status === "error") errors.push(status.error);
        },
      }
    );
    try {
      await vi.advanceTimersByTimeAsync(100);
      expect(run).toHaveBeenCalledTimes(1);
      // Another sync won the race. That is not a failure while a retry follows.
      expect(errors).toEqual(code === "conflict" ? [] : [failure]);
      await vi.advanceTimersByTimeAsync(120_000);
      expect(run).toHaveBeenCalledTimes(retryable ? 9 : 1);
      expect(errors).toHaveLength(code === "transport" ? 9 : 1);
      if (code === "protocol") return;
      watch.sync();
      await vi.advanceTimersByTimeAsync(0);
      controller.abort();
      await vi.advanceTimersByTimeAsync(120_000);
      expect(run).toHaveBeenCalledTimes(retryable ? 10 : 1);
    } finally {
      await watch.close();
      vi.useRealTimers();
    }
  }
);

it.each(["online", "visibilitychange", "the next freshness check"])(
  "resumes unsent SQL work on %s after transient retries run out",
  async (event) => {
    vi.useFakeTimers();
    const windowEvents = new EventTarget();
    const document = Object.assign(new EventTarget(), { visibilityState: "visible" });
    vi.stubGlobal("addEventListener", windowEvents.addEventListener.bind(windowEvents));
    vi.stubGlobal("removeEventListener", windowEvents.removeEventListener.bind(windowEvents));
    vi.stubGlobal("document", document);
    const controller = new AbortController();
    let commit = () => {};
    let unsent = false;
    let offline = false;
    const resource = "resource";
    const run = vi.fn(async (peer: SqlReplicaPeer) => {
      await peer.open(resource, "pull", undefined, undefined);
      if (offline) throw new SyncError("transport", "SQL round failed");
      unsent = false;
      return resource;
    });
    const watch = watchSqlSync(
      {
        syncReplica: run,
        onLocalCommit(callback: () => void) {
          commit = callback;
          return () => {};
        },
      } as unknown as Database,
      { active: () => true, open: async () => ({}) } as unknown as SqlReplicaPeer,
      {
        freshness: new StorageFreshness(),
        storage: {
          async checkSqlChanges() {
            if (offline) throw new TypeError("fetch failed");
            return { [resource]: "unchanged" };
          },
        },
        scope: "scope",
        login: "login",
        records: [],
        validate: async () => {},
        signal: controller.signal,
        onStatus: () => {},
      }
    );
    try {
      await vi.advanceTimersByTimeAsync(0);
      offline = true;
      unsent = true;
      commit();
      await vi.advanceTimersByTimeAsync(120_000);
      expect(run).toHaveBeenCalledTimes(10);
      expect(unsent).toBe(true);

      offline = false;
      const wake = async () => {
        if (event === "the next freshness check") {
          await vi.advanceTimersByTimeAsync(60_000);
          return;
        }
        const target = event === "online" ? windowEvents : document;
        target.dispatchEvent(new Event(event));
        await vi.advanceTimersByTimeAsync(0);
      };
      await wake();
      expect(run).toHaveBeenCalledTimes(11);
      expect(unsent).toBe(false);

      await wake();
      expect(run).toHaveBeenCalledTimes(11);
    } finally {
      await watch.close();
      vi.unstubAllGlobals();
      vi.useRealTimers();
    }
  }
);

it("records its own publication watermark instead of syncing it back", async () => {
  vi.useFakeTimers();
  const windowEvents = new EventTarget();
  vi.stubGlobal("addEventListener", windowEvents.addEventListener.bind(windowEvents));
  vi.stubGlobal("removeEventListener", windowEvents.removeEventListener.bind(windowEvents));
  const resource = "resource";
  let remote = "epoch:1";
  const run = vi.fn(async (peer: SqlReplicaPeer) => {
    const session = await peer.open(resource, "publish", undefined, undefined);
    await session.receipt();
    return resource;
  });
  const watch = watchSqlSync(
    { syncReplica: run, onLocalCommit: () => () => {} } as unknown as Database,
    {
      active: () => true,
      open: async () => ({
        receipt: async () => {
          remote = "epoch:2";
          return remote;
        },
      }),
    } as unknown as SqlReplicaPeer,
    {
      freshness: new StorageFreshness(),
      storage: { checkSqlChanges: async () => ({ [resource]: remote }) },
      scope: "scope",
      login: "login",
      records: [],
      validate: async () => {},
      signal: new AbortController().signal,
      onStatus: () => {},
    }
  );
  try {
    await vi.advanceTimersByTimeAsync(0);
    windowEvents.dispatchEvent(new Event("online"));
    await vi.advanceTimersByTimeAsync(120_000);
    expect(run).toHaveBeenCalledTimes(1);
  } finally {
    await watch.close();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});
