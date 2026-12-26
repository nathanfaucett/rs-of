// @vitest-environment playwright

import type { ApplicationSyncStatus, FileSystemSyncStatus } from "@ofsdk/sdk";
import { expect, it, vi } from "vitest";
import { application } from "./application.svelte";

const sdk = vi.hoisted(() => ({
  publishSession: undefined as
    | ((session: { status: string; generation: number }) => void)
    | undefined,
  reportRecords: undefined as ((status: ApplicationSyncStatus) => void) | undefined,
  attachSqlDatabase: vi.fn(() => ({ detach: async () => {} })),
  attachFileSystem: vi.fn(
    (options: { onSync?: () => void; onStatus?: (status: FileSystemSyncStatus) => void }) => ({
      detach: async () => {},
      options,
    })
  ),
}));

vi.mock("$app/paths", () => ({ resolve: (path: string) => path }));
vi.mock("$env/dynamic/public", () => ({ env: {} }));

vi.mock("@ofsdk/sdk", () => {
  const unexpected = () => {
    throw new Error("Unexpected direct sync call");
  };
  return {
    createRoomPhrase: unexpected,
    deriveRoomId: unexpected,
    fileSystemPeer: unexpected,
    normalizeRoomPhrase: unexpected,
    startDirectSyncSession: unexpected,
    watchFileSystemSync: unexpected,
    NodeSetupRequiredError: class extends Error {},
    getBrowserPeerStore: async () => {
      throw new Error("Injected peer store failure");
    },
    checkNodeHealth: vi.fn(async () => {}),
    createBrowserApplicationSdk: async (options: { onSyncStatus: typeof sdk.reportRecords }) => {
      sdk.reportRecords = options.onSyncStatus;
      return {
        ...sdk,
        subscribe(listener: typeof sdk.publishSession) {
          sdk.publishSession = listener;
        },
        async restore() {
          sdk.publishSession?.({ status: "authenticated", generation: 1 });
        },
        async signout() {
          sdk.publishSession?.({ status: "ended", generation: 4 });
        },
      };
    },
  };
});

vi.mock("$lib/store/attachments", async (importOriginal) => {
  const actual = await importOriginal<typeof import("$lib/store/attachments")>();
  const { FileSystem } = await import("@ofsdk/file-system");
  return {
    ...actual,
    openAttachmentsFileSystem: vi.fn(async () =>
      FileSystem.open("logger-test-attachments", {
        peerId: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
      })
    ),
  };
});

it("waits for both cloud attachments and ignores image callbacks after sign-out", async () => {
  const { loggerState } = await import("$lib/state/logger.svelte");
  const store = await loggerState.start();
  const { databaseName } = store;
  if (!databaseName) throw new Error("Logger test requires a persistent database");
  const onChange = vi.spyOn(store, "onChange");
  try {
    await application.restore();
    await expect.poll(() => sdk.attachFileSystem.mock.calls.length).toBe(1);
    const attached = sdk.attachFileSystem.mock.results[0]?.value;
    if (!attached) throw new Error("Image attachment did not start");
    expect(typeof attached.options.onSync).toBe("function");
    expect(onChange).not.toHaveBeenCalled();
    sdk.reportRecords?.({ status: "synced", databaseName });
    expect(application.syncStatus).toBe("connecting");
    attached.options.onStatus?.({ status: "syncing" });
    expect(application.syncStatus).toBe("syncing");
    attached.options.onStatus?.({ status: "error", error: new Error("Transfer interrupted") });
    expect(application.syncStatus).toBe("error");
    attached.options.onStatus?.({ status: "synced" });
    expect(application.syncStatus).toBe("synced");
    sdk.reportRecords?.({ status: "syncing", databaseName });
    expect(application.syncStatus).toBe("syncing");
    sdk.reportRecords?.({ status: "synced", databaseName });
    attached.options.onStatus?.({ status: "syncing" });
    expect(application.syncStatus).toBe("syncing");
    sdk.attachFileSystem.mockImplementationOnce(() => {
      throw new Error("Could not attach images");
    });
    sdk.publishSession?.({ status: "authenticated", generation: 2 });
    await expect.poll(() => application.syncError).toBe("Images need sync");
    sdk.reportRecords?.({ status: "synced", databaseName });
    attached.options.onStatus?.({ status: "synced" });
    expect(application.syncStatus).toBe("error");

    sdk.publishSession?.({ status: "authenticated", generation: 3 });
    await expect.poll(() => sdk.attachFileSystem.mock.calls.length).toBe(3);
    const current = sdk.attachFileSystem.mock.results[2]?.value;
    if (!current) throw new Error("Replacement image attachment did not start");
    current.options.onStatus?.({ status: "synced" });
    expect(application.syncStatus).toBe("connecting");
    sdk.reportRecords?.({
      status: "error",
      databaseName,
      error: new Error("Record transfer failed"),
    });
    expect(application.syncError).toBe("Records need sync");
    current.options.onStatus?.({ status: "syncing" });
    await application.signout();
    const revision = application.imageRevision;
    current.options.onStatus?.({ status: "synced" });
    current.options.onSync?.();
    expect(application.syncStatus).toBe("idle");
    expect(application.imageRevision).toBe(revision);

    sdk.attachSqlDatabase.mockImplementationOnce(() => {
      throw new Error("Could not attach records");
    });
    sdk.publishSession?.({ status: "authenticated", generation: 5 });
    await expect.poll(() => application.syncError).toBe("Records need sync");
  } finally {
    onChange.mockRestore();
    await application.signout();
  }
});
