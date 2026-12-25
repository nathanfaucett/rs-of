import { afterEach, expect, test, vi } from "vitest";
import { wakeSync } from "./sync";

const { readRoom, databaseNames, attach, detach, sync } = vi.hoisted(() => ({
  readRoom: vi.fn(),
  databaseNames: vi.fn(),
  attach: vi.fn(),
  detach: vi.fn(),
  sync: vi.fn(),
}));

vi.mock("@ofsdk/sdk", () => ({
  createBrowserApplicationSdk: async () => ({
    session: { status: "authenticated" },
    restore: async () => {},
    subscribe: () => {},
    attachSqlDatabase: attach,
  }),
}));
vi.mock("./sync-session-store", () => ({
  readSyncSession: async () => ({ node: "https://node.localhost", entries: {} }),
  saveSyncSession: vi.fn(),
}));
vi.mock("$lib/devices/vault-binding", () => ({ readVaultSyncMode: readRoom }));
vi.mock("$lib/vault/storage/local-shared-vaults", () => ({
  readSharedVaultBinding: async () => null,
}));
vi.mock("$lib/auth/sync-databases", () => ({
  syncDatabaseNames: databaseNames,
  openSyncDatabase: async () => ({ database: { close: () => {} } }),
}));

test("a Room binding during a wake keeps the owned vault attached for the next wake", async () => {
  const firstRead = Promise.withResolvers<void>();
  const finishFirst = Promise.withResolvers<string[]>();
  vi.stubGlobal("chrome", {
    runtime: { id: "test", getURL: (path: string) => `chrome-extension://test/${path}` },
  });
  readRoom.mockResolvedValue(null);
  databaseNames
    .mockImplementationOnce(() => {
      firstRead.resolve();
      return finishFirst.promise;
    })
    .mockResolvedValue(["vault"]);
  attach.mockReturnValue({ detach, sync });

  const first = wakeSync();
  await firstRead.promise;
  readRoom.mockResolvedValue({ databaseName: "vault" });
  const followUp = wakeSync();
  expect(wakeSync()).toBe(followUp);
  finishFirst.resolve(["vault"]);
  await first;
  expect(followUp).not.toBe(first);

  await followUp;
  expect(readRoom).toHaveBeenCalledTimes(2);
  expect(attach).toHaveBeenCalledTimes(1);
  expect(detach).not.toHaveBeenCalled();
  expect(sync).toHaveBeenCalledTimes(1);
});

afterEach(() => vi.unstubAllGlobals());
