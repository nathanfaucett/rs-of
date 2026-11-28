import { afterEach, describe, expect, it, vi } from "vitest";
import { createSync as createBrowserSync } from "../src/browser";
import type { SyncSDK } from "../src/core";
import { createSync as createNodeSync } from "../src/node";

afterEach(() => vi.unstubAllGlobals());

const operations = {
  "kv.create": (sdk: SyncSDK) => sdk.kv.create("Example"),
  "kv.open": (sdk: SyncSDK) => sdk.kv.open("store-id"),
  "kv.list": (sdk: SyncSDK) => sdk.kv.list(),
  "fs.create": (sdk: SyncSDK) => sdk.fs.create("Example"),
  "fs.open": (sdk: SyncSDK) => sdk.fs.open("filesystem-id"),
};

describe.each([
  ["browser", createBrowserSync],
  ["node", createNodeSync],
] as const)("%s sync SDK", (_, createSync) => {
  it.each(Object.entries(operations))("rejects %s before requesting Storage", async (name, run) => {
    const fetch = vi
      .fn()
      .mockResolvedValueOnce(Response.json({ access_token: "storage-token" }))
      .mockResolvedValueOnce(Response.json({ id: "filesystem-id", name: "Example" }));
    vi.stubGlobal("fetch", fetch);
    const getToken = vi.fn(async () => "user-token");
    const sdk = await createSync({
      apiUrl: "https://example.com/storage",
      userId: "user-id",
      clientId: "example-client",
      getToken,
      getStorageToken: vi.fn(),
    });
    try {
      await expect(run(sdk)).rejects.toThrow(
        name.startsWith("kv")
          ? "Remote KV stores are not supported"
          : "Filesystem replication is not supported"
      );
      expect(getToken).not.toHaveBeenCalled();
      expect(fetch).not.toHaveBeenCalled();
    } finally {
      await sdk.close();
    }
  });
});
