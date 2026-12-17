// @vitest-environment playwright

import { expect, it, vi } from "vitest";
import { application } from "./application.svelte";

const sdk = vi.hoisted(() => ({
  attachSqlDatabase: vi.fn(() => ({ detach: async () => {} })),
  attachFileSystem: vi.fn(),
}));

vi.mock("$app/paths", () => ({ resolve: (path: string) => path }));
vi.mock("$env/dynamic/public", () => ({ env: {} }));
vi.mock("./node-health", () => ({ checkNodeHealth: vi.fn(async () => {}) }));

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
    createBrowserApplicationSdk: async () => {
      let publish: (session: { status: string; generation: number }) => void;
      return {
        ...sdk,
        subscribe(listener: typeof publish) {
          publish = listener;
        },
        async restore() {
          publish({ status: "authenticated", generation: 1 });
        },
        async signout() {
          publish({ status: "ended", generation: 2 });
        },
      };
    },
  };
});

vi.mock("$lib/store/attachments", async (importOriginal) => {
  const actual = await importOriginal<typeof import("$lib/store/attachments")>();
  return {
    ...actual,
    openAttachmentsFileSystem: vi.fn(async () => {
      throw new Error("Injected attachment store failure");
    }),
  };
});

it("starts signed-in record sync when direct device storage cannot open", async () => {
  const { openAttachmentsFileSystem } = await import("$lib/store/attachments");
  try {
    await application.restore();
    await expect.poll(() => sdk.attachSqlDatabase.mock.calls.length).toBe(1);
    await expect.poll(() => vi.mocked(openAttachmentsFileSystem).mock.calls.length).toBe(1);
    expect(application.syncMode).toBeUndefined();
    expect(sdk.attachFileSystem).not.toHaveBeenCalled();
  } finally {
    await application.signout();
  }
});
