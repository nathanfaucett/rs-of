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

  await peer.open("logger-resource", "pull", undefined);
  await peer.open("logger-resource", "upload", undefined);

  expect(tokens.pull).toHaveBeenCalledWith("read");
  expect(tokens.upload).toHaveBeenCalledWith("read write");
});

it.each(["transport", "auth", "protocol"] as const)(
  "bounds SQL retries and retires on access denial (%s)",
  async (code) => {
    vi.useFakeTimers();
    const controller = new AbortController();
    const run = vi.fn().mockRejectedValue(new SyncError(code, "SQL round failed"));
    const watch = watchSqlSync(
      { syncReplica: run, onCommit: () => () => {} } as unknown as Database,
      { active: () => !controller.signal.aborted } as SqlReplicaPeer,
      {
        freshness: new StorageFreshness(),
        storage: { checkSqlChanges: async () => ({}) },
        scope: "scope",
        login: "login",
        records: [],
        validate: async () => {},
        signal: controller.signal,
        onStatus: () => {},
      }
    );
    try {
      await vi.advanceTimersByTimeAsync(100);
      expect(run).toHaveBeenCalledTimes(1);
      await vi.advanceTimersByTimeAsync(120_000);
      expect(run).toHaveBeenCalledTimes(code === "transport" ? 9 : 1);
      if (code === "protocol") return;
      watch.sync();
      await vi.advanceTimersByTimeAsync(0);
      controller.abort();
      await vi.advanceTimersByTimeAsync(120_000);
      expect(run).toHaveBeenCalledTimes(code === "transport" ? 10 : 1);
    } finally {
      await watch.close();
      vi.useRealTimers();
    }
  }
);
