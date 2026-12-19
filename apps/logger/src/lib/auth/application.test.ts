// @vitest-environment playwright

import { expect, it, vi } from "vitest";
import { application } from "./application.svelte";

const sdk = vi.hoisted(() => ({
  attachSqlDatabase: vi.fn(() => ({ detach: async () => {} })),
  attachFileSystem: vi.fn((options: { onSync?: () => void }) => ({
    detach: async () => {},
    options,
  })),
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

it("attaches the File System without forwarding record commits to a wake call", async () => {
  const { loggerState } = await import("$lib/state/logger.svelte");
  const store = await loggerState.start();
  const onChange = vi.spyOn(store, "onChange");
  try {
    await application.restore();
    await expect.poll(() => sdk.attachFileSystem.mock.calls.length).toBe(1);
    const attached = sdk.attachFileSystem.mock.results[0]?.value as {
      options: { onSync?: () => void };
    };
    expect(typeof attached.options.onSync).toBe("function");
    expect(onChange).not.toHaveBeenCalled();
  } finally {
    onChange.mockRestore();
    await application.signout();
  }
});
