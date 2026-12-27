// @vitest-environment playwright

import type { ApplicationSyncStatus, FileSystemSyncStatus, Identity } from "@ofsdk/sdk";
import { mount, unmount } from "svelte";
import { expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { attachmentPath } from "$lib/domain/attachment";
import { getTemplate, instantiateTemplate } from "$lib/domain/templates";
import {
  accountScopeOf,
  clearLoggerWorkspaces,
  workspaceNamesForScope,
} from "$lib/store/workspace";
import { application } from "./application.svelte";

const roomId = "4bf0569dd7a2c8764df73525224b5f319e1845af7d0ffe8dfee5ff91213d3c0c";
const phrase = "legal winner thank year wave sausage worth useful legal winner thank yellow";
const testPeerId = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";

const sdk = vi.hoisted(() => ({
  roomSelected: false,
  onCallback: undefined as (() => void) | undefined,
  publishSession: undefined as
    | ((session: {
        status: string;
        generation: number;
        identity?: Identity;
        userName?: string;
        userEmail?: string;
      }) => void)
    | undefined,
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
        subscribe(listener: typeof sdk.publishSession) {
          sdk.publishSession = listener;
        },
        async restore() {
          sdk.publishSession?.({ status: "authenticated", generation: 1 });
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
    async hasAttachmentContent(path: string, root = attachmentsRoot) {
      try {
        await (await openAttachmentsFileSystem(root)).entry(path);
        return true;
      } catch {
        return false;
      }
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
  const { loggerState } = await import("$lib/state/logger.svelte");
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
  const scopeA = accountScopeOf(identityA);
  const scopeB = accountScopeOf(identityB);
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

    // Account B sign-in: switches to isolated DB & FS, never attaches Account A's data.
    sdk.onCallback = () =>
      sdk.publishSession?.({
        status: "authenticated",
        generation: 11,
        identity: identityB,
        userName: "bob",
      });
    await application.handleSigninCallback(new URL("https://logger.test/callback?code=b"));
    await expect.poll(() => sdk.attachFileSystem.mock.calls.length).toBe(2);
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
    expect(await loggerState.store?.getAttachment(photoB1.id)).toBeUndefined();
    expect(await loggerState.store?.getAttachment(photoB2.id)).toBeUndefined();
    expect(await readAttachmentContent(photoB1.path, "logger-attachments")).toBeUndefined();
  } finally {
    sdk.onCallback = undefined;
    await application.signout();
    await clearLoggerWorkspaces();
  }
});
