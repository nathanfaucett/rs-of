// @vitest-environment playwright

import type { ApplicationSyncStatus, FileSystemSyncStatus, Identity } from "@ofsdk/sdk";
import { CommitError, Transaction } from "@ofsdk/sql";
import { mount, unmount } from "svelte";
import { expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { attachmentPath } from "$lib/domain/attachment";
import { getTemplate, instantiateTemplate } from "$lib/domain/templates";
import {
  accountScopeOf,
  clearLoggerWorkspaces,
  commitAccountWorkspace,
  readActiveWorkspace,
  workspaceNamesForScope,
} from "$lib/store/workspace";
import { application } from "./application.svelte";

const roomId = "4bf0569dd7a2c8764df73525224b5f319e1845af7d0ffe8dfee5ff91213d3c0c";
const phrase = "legal winner thank year wave sausage worth useful legal winner thank yellow";
const testPeerId = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
const defaultIdentity: Identity = {
  issuer: "https://node.test/idp",
  subject: "user-default",
  application: "https://logger.test",
  clientId: "client-default",
};

type MockSession = {
  status: string;
  generation: number;
  identity?: Identity;
  userName?: string;
  userEmail?: string;
};

const sdk = vi.hoisted(() => ({
  roomSelected: false,
  storageBaseUrl: "https://node.test/storage",
  currentSession: { status: "unauthenticated", generation: 0 } as MockSession,
  onCallback: undefined as (() => void) | undefined,
  publishSession: undefined as ((session: MockSession) => void) | undefined,
  reportRecords: undefined as ((status: ApplicationSyncStatus) => void) | undefined,
  attachSqlDatabase: vi.fn((_options: unknown) => ({ detach: async () => {} })),
  attachFileSystem: vi.fn(
    (options: {
      fileSystem: { storageName: string };
      name?: string;
      onSync?: () => void;
      onStatus?: (status: FileSystemSyncStatus) => void;
    }) => ({
      detach: async () => {},
      options,
    })
  ),
}));

vi.mock("$app/paths", () => ({ resolve: (path: string) => path }));
vi.mock("$app/navigation", () => ({ goto: vi.fn(async () => {}) }));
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
        get session() {
          return sdk.currentSession;
        },
        subscribe(listener: (session: MockSession) => void) {
          sdk.publishSession = (session: MockSession) => {
            sdk.currentSession = session;
            listener(session);
          };
        },
        async restore() {
          sdk.publishSession?.({
            status: "authenticated",
            generation: 1,
            identity: defaultIdentity,
          });
        },
        async handleSigninCallback() {
          sdk.onCallback?.();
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
  const { attachmentsDir, attachmentsRoot } = await import("$lib/domain/attachment");
  const handles = new Map<string, ReturnType<typeof FileSystem.open>>();
  const openAttachmentsFileSystem = vi.fn((root = attachmentsRoot) => {
    let pending = handles.get(root);
    if (!pending) {
      pending = (async () => {
        const fs = await FileSystem.open(`test-${root}`, { peerId: testPeerId });
        await fs.createDir(attachmentsDir).catch(() => {});
        return fs;
      })();
      handles.set(root, pending);
    }
    return pending;
  });
  return {
    ...actual,
    openAttachmentsFileSystem,
    async closeAttachmentsFileSystem(root = attachmentsRoot) {
      const pending = handles.get(root);
      if (!pending) return;
      handles.delete(root);
      (await pending).close();
    },
    async writeAttachmentContent(
      attachment: { path: string },
      bytes: Uint8Array,
      root = attachmentsRoot
    ) {
      await (await openAttachmentsFileSystem(root)).write(attachment.path, bytes);
    },
    async readAttachmentContent(path: string, root = attachmentsRoot) {
      try {
        return await (await openAttachmentsFileSystem(root)).read(path);
      } catch {
        return undefined;
      }
    },
    async retireAttachmentPath(path: string, root = attachmentsRoot) {
      await (await openAttachmentsFileSystem(root)).retireFile(path);
    },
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
      await expect.element(page.getByText("Records: Synced")).toBeVisible();
      await expect.element(page.getByText("Images: Needs attention")).toBeVisible();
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
    sdk.publishSession?.({ status: "authenticated", generation: 2, identity: defaultIdentity });
    await expect.poll(() => application.syncError).toBe("Images need sync");
    sdk.reportRecords?.({ status: "synced", databaseName });
    attached.options.onStatus?.({ status: "synced" });
    expect(application.syncStatus).toBe("error");

    sdk.publishSession?.({ status: "authenticated", generation: 3, identity: defaultIdentity });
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
    sdk.publishSession?.({ status: "authenticated", generation: 5, identity: defaultIdentity });
    await expect.poll(() => application.syncError).toBe("Records need sync");

    sdk.publishSession?.({ status: "authenticated", generation: 6, identity: defaultIdentity });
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
    sdk.roomSelected = false;
    onChange.mockRestore();
    await application.signout();
  }
});

async function addPhoto(logId: string, fieldId: string, bytes: number[]) {
  const { loggerState } = await import("$lib/state/logger.svelte");
  const store = loggerState.store;
  if (!store) throw new Error("Logger store is not open");
  const id = crypto.randomUUID();
  const path = attachmentPath(id, "image/webp");
  await store.createEntry(logId, {
    occurredAt: "2026-06-15T12:00:00.000Z",
    values: { [fieldId]: { kind: "image", attachmentIds: [id] } },
    newAttachments: [
      {
        attachment: {
          id,
          logId,
          entryId: null,
          fieldId,
          path,
          mediaType: "image/webp",
          sizeBytes: bytes.length,
          width: null,
          height: null,
          caption: null,
          createdAt: "2026-06-15T12:00:00.000Z",
        },
        bytes: new Uint8Array(bytes),
      },
    ],
  });
  return { id, path };
}

async function createLogWithImage(templateId: string) {
  const { loggerState } = await import("$lib/state/logger.svelte");
  const store = loggerState.store;
  if (!store) throw new Error("Logger store is not open");
  const template = getTemplate(templateId);
  if (!template) throw new Error(`Missing template ${templateId}`);
  const draft = instantiateTemplate(template, "2026-06-15T12:00:00.000Z", "UTC");
  const { log, fields } = await store.createLog(
    draft.log,
    draft.fields.map((field) => ({ ...field, required: false }))
  );
  const imageField = fields.find((field) => field.kind === "image");
  if (!imageField) throw new Error(`Missing image field in ${templateId}`);
  await loggerState.refresh();
  return { log, imageField };
}

it("isolates logs and images across accounts while keeping local editing and clear account state", async () => {
  const { LogController, loggerState } = await import("$lib/state/logger.svelte");
  const { readAttachmentContent } = await import("$lib/store/attachments");
  const { default: Settings } = await import("../../routes/(app)/settings/+page.svelte");

  const identityA: Identity = {
    issuer: "https://node.test/idp",
    subject: "user-a",
    application: "https://logger.test",
    clientId: "client-a",
  };
  const identityB: Identity = {
    issuer: "https://node.test/idp",
    subject: "user-b",
    application: "https://logger.test",
    clientId: "client-a",
  };
  const scopeA = accountScopeOf(identityA, sdk.storageBaseUrl);
  const scopeB = accountScopeOf(identityB, sdk.storageBaseUrl);
  const namesB = await workspaceNamesForScope(scopeB);

  await clearLoggerWorkspaces();
  sdk.roomSelected = false;
  sdk.attachSqlDatabase.mockClear();
  sdk.attachFileSystem.mockClear();

  try {
    await loggerState.start();
    const meals = await createLogWithImage("meals");
    const photoA1 = await addPhoto(meals.log.id, meals.imageField.id, [1, 2, 3]);

    // First sign-in: Account A claims the unclaimed default workspace.
    sdk.onCallback = () =>
      sdk.publishSession?.({
        status: "authenticated",
        generation: 10,
        identity: identityA,
        userName: "alice",
      });
    await application.handleSigninCallback(new URL("https://logger.test/callback?code=a"));
    await expect.poll(() => sdk.attachFileSystem.mock.calls.length).toBe(1);
    expect(application.activeAccountLabel).toBe("alice");
    expect(application.workspaceAccount).toEqual({ scope: scopeA, label: "alice" });
    expect(application.accountSwitchNotice).toBeNull();
    expect(sdk.attachSqlDatabase).toHaveBeenLastCalledWith(
      expect.objectContaining({
        creationKey: "logger",
        database: expect.objectContaining({ storageName: "logger" }),
      })
    );
    expect(sdk.attachFileSystem).toHaveBeenLastCalledWith(
      expect.objectContaining({
        name: "logger-attachments",
        fileSystem: expect.objectContaining({ storageName: "test-logger-attachments" }),
      })
    );

    // Sign out: Account A workspace stays open and editable offline.
    await application.signout();
    expect(application.isAuthenticated).toBe(false);
    expect(application.workspaceAccount?.label).toBe("alice");
    const photoA2 = await addPhoto(meals.log.id, meals.imageField.id, [4, 5, 6]);
    const signedOutSettings = mount(Settings, { target: document.body });
    try {
      await expect.element(page.getByText(/Showing local data for alice\./)).toBeVisible();
    } finally {
      await unmount(signedOutSettings);
    }

    const oldStore = loggerState.store;
    if (!oldStore) throw new Error("Missing Account A workspace");
    const controller = new LogController(meals.log.id);
    await controller.start();
    const id = crypto.randomUUID();
    const path = attachmentPath(id, "image/webp");
    const occurredAt = "2026-06-16T12:00:00.000Z";
    const recoveryStarted = Promise.withResolvers<void>();
    const resumeRecovery = Promise.withResolvers<void>();
    const commit = Transaction.prototype.commit;
    const loseResult = vi
      .spyOn(Transaction.prototype, "commit")
      .mockImplementationOnce(async function (this: Transaction) {
        await commit.call(this);
        throw new CommitError(new Error("Commit result lost"));
      });
    const read = oldStore.getEntry.bind(oldStore);
    const holdRead = vi.spyOn(oldStore, "getEntry").mockImplementationOnce(async (entryId) => {
      const entry = await read(entryId);
      recoveryStarted.resolve();
      await resumeRecovery.promise;
      return entry;
    });
    const save = controller
      .createEntry({
        occurredAt,
        values: { [meals.imageField.id]: { kind: "image", attachmentIds: [id] } },
        save: {},
        newAttachments: [
          {
            attachment: {
              id,
              path,
              fieldId: meals.imageField.id,
              logId: meals.log.id,
              entryId: null,
              mediaType: "image/webp",
              sizeBytes: 1,
              width: null,
              height: null,
              caption: null,
              createdAt: occurredAt,
            },
            bytes: Uint8Array.of(37),
          },
        ],
      })
      .catch((error: unknown) => error);
    try {
      await Promise.race([
        recoveryStarted.promise,
        save.then(() => {
          throw new Error("The old save did not reach recovery.");
        }),
      ]);
      loseResult.mockRestore();
      holdRead.mockRestore();

      // Account B signs in while Account A's recovery is suspended.
      sdk.onCallback = () =>
        sdk.publishSession?.({
          status: "authenticated",
          generation: 11,
          identity: identityB,
          userName: "bob",
        });
      await application.handleSigninCallback(new URL("https://logger.test/callback?code=b"));
      await expect.poll(() => sdk.attachFileSystem.mock.calls.length).toBe(2);
      resumeRecovery.resolve();
      expect(await save).toBeInstanceOf(Error);
    } finally {
      resumeRecovery.resolve();
      loseResult.mockRestore();
      holdRead.mockRestore();
      controller.stop();
    }
    expect(await loggerState.store?.getAttachment(id)).toBeUndefined();
    expect(application.activeAccountLabel).toBe("bob");
    expect(application.accountSwitchNotice).toContain("alice");
    expect(loggerState.logs).toEqual([]);
    expect(sdk.attachSqlDatabase).toHaveBeenLastCalledWith(
      expect.objectContaining({
        creationKey: "logger",
        database: expect.objectContaining({ storageName: namesB.databaseName }),
      })
    );
    expect(sdk.attachFileSystem).toHaveBeenLastCalledWith(
      expect.objectContaining({
        name: "logger-attachments",
        fileSystem: expect.objectContaining({ storageName: `test-${namesB.fileSystemName}` }),
      })
    );
    expect(await readAttachmentContent(photoA1.path, namesB.fileSystemName)).toBeUndefined();
    const bobSettings = mount(Settings, { target: document.body });
    try {
      await expect.element(page.getByText("Signed in as bob.")).toBeVisible();
      await expect.element(page.getByText(/Switched local data from alice to bob\./)).toBeVisible();
    } finally {
      await unmount(bobSettings);
    }

    const walks = await createLogWithImage("walks");
    const photoB1 = await addPhoto(walks.log.id, walks.imageField.id, [7, 8, 9]);
    await application.signout();
    const photoB2 = await addPhoto(walks.log.id, walks.imageField.id, [10, 11, 12]);

    // Return to Account A: restores Account A's workspace and offline edits without Account B's data.
    sdk.onCallback = () =>
      sdk.publishSession?.({
        status: "authenticated",
        generation: 12,
        identity: identityA,
        userName: "alice",
      });
    await application.handleSigninCallback(new URL("https://logger.test/callback?code=a2"));
    await expect.poll(() => sdk.attachFileSystem.mock.calls.length).toBe(3);
    expect(application.activeAccountLabel).toBe("alice");
    expect(application.accountSwitchNotice).toContain("bob");
    expect(loggerState.logs.map((log) => log.name)).toEqual(["Meals"]);
    expect((await loggerState.store?.readAttachment(photoA1.id))?.content).toBeDefined();
    expect((await loggerState.store?.readAttachment(photoA2.id))?.content).toBeDefined();
    expect((await loggerState.store?.readAttachment(id))?.status).toBe("local");
    expect(await loggerState.store?.getAttachment(photoB1.id)).toBeUndefined();
    expect(await loggerState.store?.getAttachment(photoB2.id)).toBeUndefined();
    expect(await readAttachmentContent(photoB1.path, "logger-attachments")).toBeUndefined();
  } finally {
    sdk.onCallback = undefined;
    await application.signout();
    await clearLoggerWorkspaces();
  }
});

it("keeps previous workspace committed and avoids sync or room repair errors when open fails during switch", async () => {
  const { LoggerStore } = await import("$lib/store/logger");
  const { loggerState } = await import("$lib/state/logger.svelte");
  const identityA: Identity = {
    issuer: "https://node.test/idp",
    subject: "fail-open-a",
    application: "https://logger.test",
    clientId: "client-a",
  };
  const identityB: Identity = {
    issuer: "https://node.test/idp",
    subject: "fail-open-b",
    application: "https://logger.test",
    clientId: "client-a",
  };
  const scopeA = accountScopeOf(identityA, sdk.storageBaseUrl);
  await clearLoggerWorkspaces();
  sdk.roomSelected = false;
  try {
    sdk.onCallback = () =>
      sdk.publishSession?.({
        status: "authenticated",
        generation: 20,
        identity: identityA,
        userName: "alice",
      });
    await application.handleSigninCallback(new URL("https://logger.test/callback?code=fail-a"));
    expect((await readActiveWorkspace()).account?.scope).toBe(scopeA);

    const openSpy = vi.spyOn(LoggerStore, "open").mockRejectedValueOnce(new Error("Disk full"));
    try {
      sdk.onCallback = () =>
        sdk.publishSession?.({
          status: "authenticated",
          generation: 21,
          identity: identityB,
          userName: "bob",
        });
      await expect(
        application.handleSigninCallback(new URL("https://logger.test/callback?code=fail-b"))
      ).rejects.toThrow("Disk full");
    } finally {
      openSpy.mockRestore();
    }

    expect((await readActiveWorkspace()).account?.scope).toBe(scopeA);
    expect(loggerState.error).toBe("Disk full");
    expect(application.workspaceReady).toBe(false);
    expect(application.syncError).toBeUndefined();
    expect(application.roomNeedsRepair).toBe(false);
  } finally {
    sdk.onCallback = undefined;
    await application.signout();
    await clearLoggerWorkspaces();
  }
});

it("redirects /logs routes to / and updates notice on cross-tab refresh while signed out", async () => {
  const { goto } = await import("$app/navigation");
  const { loggerRoomLock } = await import("$lib/devices/sync-binding");
  const { loggerState } = await import("$lib/state/logger.svelte");
  const identityA: Identity = {
    issuer: "https://node.test/idp",
    subject: "tab-a",
    application: "https://logger.test",
    clientId: "client-a",
  };
  const identityB: Identity = {
    issuer: "https://node.test/idp",
    subject: "tab-b",
    application: "https://logger.test",
    clientId: "client-a",
  };
  const scopeB = accountScopeOf(identityB, sdk.storageBaseUrl);
  const namesB = await workspaceNamesForScope(scopeB);
  const previousPath = location.pathname;
  await clearLoggerWorkspaces();
  sdk.roomSelected = false;
  const channel = new BroadcastChannel(loggerRoomLock);
  try {
    sdk.onCallback = () =>
      sdk.publishSession?.({
        status: "authenticated",
        generation: 30,
        identity: identityA,
        userName: "alice",
      });
    await application.handleSigninCallback(new URL("https://logger.test/callback?code=tab-a"));
    await application.signout();
    await commitAccountWorkspace({
      databaseName: namesB.databaseName,
      fileSystemName: namesB.fileSystemName,
      account: { scope: scopeB, label: "bob" },
    });
    vi.mocked(goto).mockClear();
    history.replaceState(null, "", "/logs/old-log-id");
    channel.postMessage("refresh");

    await expect.poll(() => loggerState.workspace?.account?.scope, { timeout: 10000 }).toBe(scopeB);
    expect(goto).toHaveBeenCalledWith("/", { replaceState: true });
    expect(application.accountSwitchNotice).toContain("Switched local data from alice to bob.");
  } finally {
    channel.close();
    history.replaceState(null, "", previousPath);
    sdk.onCallback = undefined;
    await application.signout();
    await clearLoggerWorkspaces();
  }
});

it("discards stale LogController.load results after a workspace switch", async () => {
  const { LogController, loggerState } = await import("$lib/state/logger.svelte");
  await clearLoggerWorkspaces();
  const store = await loggerState.start();
  const { log } = await createLogWithImage("meals");
  const controller = new LogController(log.id);
  await controller.start();
  expect(controller.log?.id).toBe(log.id);

  let releaseHistory!: (value: Awaited<ReturnType<typeof store.readHistory>>) => void;
  const pendingHistory = new Promise<Awaited<ReturnType<typeof store.readHistory>>>((resolve) => {
    releaseHistory = resolve;
  });
  const staleHistory = await store.readHistory(log.id);
  const readSpy = vi.spyOn(store, "readHistory").mockReturnValueOnce(pendingHistory);
  try {
    const staleLoad = controller.load();
    await vi.waitFor(() => expect(readSpy).toHaveBeenCalledOnce());
    loggerState.beginWorkspaceSwitch();
    expect(controller.history).toBeUndefined();
    releaseHistory(staleHistory);
    await staleLoad;
    expect(controller.history).toBeUndefined();
  } finally {
    readSpy.mockRestore();
    controller.stop();
    await clearLoggerWorkspaces();
  }
});

it("fails closed without attaching when an authenticated session is missing verified identity", async () => {
  await clearLoggerWorkspaces();
  sdk.roomSelected = false;
  sdk.attachSqlDatabase.mockClear();
  sdk.attachFileSystem.mockClear();
  try {
    sdk.onCallback = () =>
      sdk.publishSession?.({
        status: "authenticated",
        generation: 40,
      });
    await expect(
      application.handleSigninCallback(new URL("https://logger.test/callback?code=no-id"))
    ).rejects.toThrow("missing verified identity");
    expect(sdk.attachSqlDatabase).not.toHaveBeenCalled();
    expect(sdk.attachFileSystem).not.toHaveBeenCalled();
    expect(application.syncError).toBeUndefined();
    expect(application.roomNeedsRepair).toBe(false);
  } finally {
    sdk.onCallback = undefined;
    await application.signout();
    await clearLoggerWorkspaces();
  }
});
