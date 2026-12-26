import type { StorageClient } from "@ofsdk/storage-client";
import { expect, it, vi } from "vitest";
import { storageSqlPeer } from "./sql-sync.js";

const tokens = vi.hoisted(() => ({
  pull: vi.fn(),
  upload: vi.fn(),
}));

vi.mock("@ofsdk/storage-sync-client", () => ({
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
  },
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
