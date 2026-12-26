// @vitest-environment playwright

import type { ApplicationSyncStatus, FileSystemSyncStatus } from "@ofsdk/sdk";
import { mount, unmount } from "svelte";
import { expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { application } from "./application.svelte";

const roomId = "4bf0569dd7a2c8764df73525224b5f319e1845af7d0ffe8dfee5ff91213d3c0c";
const phrase = "legal winner thank year wave sausage worth useful legal winner thank yellow";

const sdk = vi.hoisted(() => ({
  roomSelected: false,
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
    checkSignalingUrl: unexpected,
    createRoomPhrase: unexpected,
    deriveRoomId: async () => roomId,
    normalizeRoomPhrase: (value: string) => value,
    PeerPairing: unexpected,
    pairingQuery: unexpected,
    pairingQueryKey: "pair",
    parsePairingQuery: unexpected,
    watchApprovedPeers: unexpected,
    watchPeerPresence: unexpected,
    fileSystemPeer: unexpected,
    startDirectSyncSession: unexpected,
    watchFileSystemSync: unexpected,
    NodeSetupRequiredError: class extends Error {},
    getBrowserPeerStore: async () => {
      if (!sdk.roomSelected) throw new Error("No peer store configured");
      return {
        reloadSettings: async () => ({ roomId, signalingUrl: "wss://signaling.test" }),
        saveSettings: async () => {},
      };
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

it("shows cloud attachment progress and ignores retired image callbacks", async () => {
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
    const { default: Settings } = await import("../../routes/(app)/settings/+page.svelte");
    const settings = mount(Settings, { target: document.body });
    try {
      await expect.element(page.getByText("Images need sync", { exact: true })).toBeVisible();
      attached.options.onStatus?.({ status: "synced" });
      await expect
        .element(page.getByText("Images need sync", { exact: true }))
        .not.toBeInTheDocument();
    } finally {
      await unmount(settings);
    }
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

    sdk.publishSession?.({ status: "authenticated", generation: 6 });
    await expect.poll(() => sdk.attachFileSystem.mock.calls.length).toBe(4);
    const retired = sdk.attachFileSystem.mock.results[3]?.value;
    if (!retired) throw new Error("Image attachment did not start before the Room claim");
    retired.options.onStatus?.({ status: "syncing" });
    expect(application.syncStatus).toBe("syncing");
    sdk.roomSelected = true;
    await application.allowDirect(roomId, phrase);
    expect(application.syncMode?.kind).toBe("direct");
    const roomRevision = application.imageRevision;
    retired.options.onStatus?.({ status: "error", error: new Error("Late upload error") });
    retired.options.onSync?.();
    expect(application.syncStatus).toBe("idle");
    expect(application.imageRevision).toBe(roomRevision);
  } finally {
    if (application.syncMode) await application.resetSyncChain(application.syncMode);
    onChange.mockRestore();
    await application.signout();
  }
});
