import { type ApplicationSdk, createBrowserApplicationSdk } from "@ofsdk/sdk";
import { afterEach, expect, test, vi } from "vitest";
import { syncState, wakeSync } from "./sync";

const { session, databaseNames, attach, detach, sync } = vi.hoisted(() => ({
  session: {
    status: "authenticated",
    generation: 1,
    identity: { issuer: "https://node.localhost", application: "extension", subject: "first" },
  },
  databaseNames: vi.fn(),
  attach: vi.fn(),
  detach: vi.fn(),
  sync: vi.fn(),
}));

vi.mock("@ofsdk/sdk", { spy: true });
vi.mock("./sync-session-store", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./sync-session-store")>()),
  readSyncSession: async () => ({ node: "https://node.localhost", entries: {} }),
}));
vi.mock("$lib/auth/sync-databases", () => ({
  syncDatabaseNames: databaseNames,
  openSyncDatabase: async () => ({ database: { close: () => {} } }),
}));

test("a later wake reuses the attachment, but a different account cannot attach the profile", async () => {
  vi.mocked(createBrowserApplicationSdk).mockResolvedValue({
    session,
    restore: async () => {},
    subscribe: () => {},
    attachSqlDatabase: attach,
  } as unknown as ApplicationSdk);
  const firstRead = Promise.withResolvers<void>();
  const finishFirst = Promise.withResolvers<string[]>();
  vi.stubGlobal("chrome", {
    runtime: {
      id: "test",
      getURL: (path: string) => `chrome-extension://test/${path}`,
      sendMessage: async () => {},
    },
  });
  databaseNames
    .mockImplementationOnce(() => {
      firstRead.resolve();
      return finishFirst.promise;
    })
    .mockResolvedValue(["vault"]);
  attach.mockReturnValue({ detach, sync });

  const first = wakeSync();
  await firstRead.promise;
  const followUp = wakeSync();
  expect(wakeSync()).toBe(followUp);
  finishFirst.resolve(["vault"]);
  await first;
  expect(followUp).not.toBe(first);

  await followUp;
  expect(attach).toHaveBeenCalledTimes(1);
  expect(detach).not.toHaveBeenCalled();
  expect(sync).toHaveBeenCalledTimes(1);

  session.identity.subject = "second";
  session.generation++;
  await wakeSync();
  expect(detach).toHaveBeenCalledTimes(1);
  expect(attach).toHaveBeenCalledTimes(1);
  expect(syncState().errors["sync"]).toContain("another account");
});

afterEach(() => vi.unstubAllGlobals());
