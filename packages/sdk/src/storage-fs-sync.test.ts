import type { FileSystem, SyncTransport } from "@ofsdk/file-system";
import {
  type FileSystemSyncTarget,
  type StorageClient,
  StorageOperationError,
} from "@ofsdk/storage-client";
import { describe, expect, it, vi } from "vitest";
import { StorageFreshness } from "./storage-freshness.js";
import { watchStorageFileSystem } from "./storage-fs-sync.js";

class FakeFileSystem {
  entries = new Map<string, { revision: string; hasContent: boolean }>();
  listener: (() => void) | undefined;
  editDuringMetadata: (() => void) | undefined;
  private localChange = false;

  onMetadataChange(listener: () => void) {
    this.listener = listener;
    return () => {
      this.listener = undefined;
    };
  }

  async exchangeMetadata() {
    const edit = this.editDuringMetadata;
    this.editDuringMetadata = undefined;
    this.localChange = edit !== undefined;
    edit?.();
  }

  private selected: Map<string, string> | undefined;

  async openContentCursor() {
    return {
      begin() {},
      local_changed: () => this.localChange,
      acknowledge: () => {
        this.selected = new Map([...this.entries].map(([path, entry]) => [path, entry.revision]));
      },
      free() {},
    };
  }

  async selectContent(_cursor: unknown, full: boolean) {
    return {
      files: [...this.entries]
        .filter(([path, entry]) => full || this.selected?.get(path) !== entry.revision)
        .map(([path, entry]) => ({ path, ...entry })),
      full: full || !this.selected,
    };
  }

  async serveFile() {}

  async fetchFileFrom() {}
}

const checkpoint = "00000000-0000-7000-8000-000000000001";

function fakeConnection(target?: FileSystemSyncTarget): SyncTransport & { close(): void } {
  return {
    async send() {},
    async receive() {
      return target?.mode === "metadata" ? new TextEncoder().encode(checkpoint) : Uint8Array.of(0);
    },
    canApply: () => true,
    close() {},
  };
}

describe("watchStorageFileSystem", () => {
  it("opens content sessions only for missing or changed revisions after initial verification", async () => {
    const fileSystem = new FakeFileSystem();
    fileSystem.entries.set("/unchanged", { revision: "r1", hasContent: true });
    const targets: FileSystemSyncTarget[] = [];
    const client = {
      async getFileSystemWatermark() {
        return "initial";
      },
      async ensureFileSystem() {
        return { id: "resource" };
      },
      async openFileSystemSync(_id: string, target: FileSystemSyncTarget) {
        targets.push(target);
        return fakeConnection(target);
      },
    } as unknown as StorageClient;
    const controller = new AbortController();
    const watcher = watchStorageFileSystem(
      { fileSystem: fileSystem as unknown as FileSystem },
      client,
      controller.signal,
      () => {},
      new StorageFreshness()
    );

    await watcher.finished();
    expect(targets).toHaveLength(2);
    expect(targets[1]).toEqual({ mode: "upload", path: "/unchanged" });

    fileSystem.listener?.();
    await watcher.finished();
    expect(targets).toHaveLength(3);
    expect(targets[2]).toEqual({ mode: "metadata", checkpoint });

    fileSystem.entries.set("/unchanged", { revision: "r2", hasContent: true });
    fileSystem.entries.set("/missing", { revision: "r3", hasContent: false });
    fileSystem.listener?.();
    await watcher.finished();
    expect(targets.slice(3)).toEqual([
      { mode: "metadata", checkpoint },
      { mode: "upload", path: "/unchanged" },
      { mode: "download", path: "/missing" },
    ]);

    watcher.verify();
    await watcher.finished();
    expect(targets.slice(6)).toEqual([
      { mode: "metadata" },
      { mode: "upload", path: "/unchanged" },
      { mode: "download", path: "/missing" },
    ]);
    controller.abort();
  });
});

it("retries a timed-out File System exchange without another local edit", async () => {
  vi.useFakeTimers();
  const controller = new AbortController();
  try {
    const fileSystem = new FakeFileSystem();
    const open = vi
      .fn()
      .mockRejectedValueOnce(new DOMException("Exchange timed out", "TimeoutError"))
      .mockImplementation(async (_id: string, target: FileSystemSyncTarget) =>
        fakeConnection(target)
      );
    const watcher = watchStorageFileSystem(
      { fileSystem: fileSystem as unknown as FileSystem },
      {
        ensureFileSystem: async () => ({ id: "resource" }),
        getFileSystemWatermark: async () => "initial",
        openFileSystemSync: open,
      } as unknown as StorageClient,
      controller.signal,
      () => controller.signal.throwIfAborted(),
      new StorageFreshness()
    );

    await vi.advanceTimersByTimeAsync(100);
    expect(open).toHaveBeenCalledTimes(1);
    fileSystem.listener?.();
    fileSystem.listener?.();
    await vi.advanceTimersByTimeAsync(250);
    await watcher.finished();
    expect(open).toHaveBeenCalledTimes(2);
  } finally {
    controller.abort();
    vi.useRealTimers();
  }
});

it("reconciles local edits made during metadata exchange before opening content sessions", async () => {
  const controller = new AbortController();
  const fileSystem = new FakeFileSystem();
  fileSystem.editDuringMetadata = () => {
    fileSystem.entries.set("/image", { revision: "r1", hasContent: true });
  };
  const modes: string[] = [];
  const watcher = watchStorageFileSystem(
    { fileSystem: fileSystem as unknown as FileSystem },
    {
      ensureFileSystem: async () => ({ id: "resource" }),
      getFileSystemWatermark: async () => "initial",
      async openFileSystemSync(_id: string, target: FileSystemSyncTarget) {
        modes.push(target.mode);
        return fakeConnection(target);
      },
    } as unknown as StorageClient,
    controller.signal,
    () => controller.signal.throwIfAborted(),
    new StorageFreshness()
  );
  try {
    await watcher.finished();
    expect(modes).toEqual(["metadata", "metadata", "upload"]);
  } finally {
    controller.abort();
  }
});

it("bounds parallel content sessions on first attachment", async () => {
  const controller = new AbortController();
  const fileSystem = new FakeFileSystem();
  for (let index = 0; index < 8; index++) {
    fileSystem.entries.set(`/photo-${index}`, { revision: "r1", hasContent: true });
  }
  const receipts: (() => void)[] = [];
  let opened = 0;
  const watcher = watchStorageFileSystem(
    { fileSystem: fileSystem as unknown as FileSystem },
    {
      ensureFileSystem: async () => ({ id: "resource" }),
      getFileSystemWatermark: async () => "initial",
      async openFileSystemSync(_id: string, target: FileSystemSyncTarget) {
        const connection = fakeConnection(target);
        if (target.mode === "metadata") return connection;
        opened++;
        const reply = new Promise<Uint8Array>((resolve) => {
          receipts.push(() => resolve(Uint8Array.of(0)));
        });
        return { ...connection, receive: () => reply };
      },
    } as unknown as StorageClient,
    controller.signal,
    () => controller.signal.throwIfAborted(),
    new StorageFreshness()
  );
  try {
    await vi.waitFor(() => expect(opened).toBe(4));
    for (const receipt of receipts.splice(0)) receipt();
    await vi.waitFor(() => expect(opened).toBe(8));
    for (const receipt of receipts.splice(0)) receipt();
    await watcher.finished();
  } finally {
    controller.abort();
    for (const receipt of receipts) receipt();
    await watcher.finished();
  }
});

it("checks idle File System freshness without opening unchanged exchanges", async () => {
  vi.useFakeTimers();
  const document = Object.assign(new EventTarget(), { visibilityState: "visible" });
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", new EventTarget());
  const controller = new AbortController();
  try {
    let revision = "first";
    const getFileSystemWatermark = vi.fn(async () => revision);
    const openFileSystemSync = vi.fn(async (_id: string, target: FileSystemSyncTarget) =>
      fakeConnection(target)
    );
    const client = {
      ensureFileSystem: async () => ({ id: "resource" }),
      openFileSystemSync,
      getFileSystemWatermark,
    } as unknown as StorageClient;
    const freshness = new StorageFreshness();
    const watcher = watchStorageFileSystem(
      { fileSystem: new FakeFileSystem() as unknown as FileSystem },
      client,
      controller.signal,
      () => {},
      freshness
    );
    await watcher.finished();
    expect(openFileSystemSync).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(59_999);
    expect(getFileSystemWatermark).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(getFileSystemWatermark).toHaveBeenCalledTimes(2);
    expect(openFileSystemSync).toHaveBeenCalledTimes(1);

    revision = "remote";
    await vi.advanceTimersByTimeAsync(60_000);
    await watcher.finished();
    expect(openFileSystemSync).toHaveBeenCalledTimes(2);
    expect(getFileSystemWatermark).toHaveBeenCalledTimes(3);
    document.visibilityState = "hidden";
    revision = "missed";
    await vi.advanceTimersByTimeAsync(60_000);
    expect(getFileSystemWatermark).toHaveBeenCalledTimes(3);

    document.visibilityState = "visible";
    document.dispatchEvent(new Event("visibilitychange"));
    await vi.advanceTimersByTimeAsync(0);
    await watcher.finished();
    expect(getFileSystemWatermark).toHaveBeenCalledTimes(4);
    expect(openFileSystemSync).toHaveBeenCalledTimes(3);

    getFileSystemWatermark.mockRejectedValueOnce(new StorageOperationError(403, "Access lost"));
    await vi.advanceTimersByTimeAsync(60_000);
    expect(getFileSystemWatermark).toHaveBeenCalledTimes(5);
    expect(openFileSystemSync).toHaveBeenCalledTimes(3);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(getFileSystemWatermark).toHaveBeenCalledTimes(5);
  } finally {
    controller.abort();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});

it("ensures the explicit remote File System name when local storageName differs", async () => {
  const controller = new AbortController();
  const ensureFileSystem = vi.fn(async () => ({ id: "resource" }));
  const fileSystem = Object.assign(new FakeFileSystem(), {
    storageName: "logger-attachments-local-account",
  });
  const watcher = watchStorageFileSystem(
    {
      fileSystem: fileSystem as unknown as FileSystem,
      name: "logger-attachments",
    },
    {
      ensureFileSystem,
      getFileSystemWatermark: async () => "initial",
      openFileSystemSync: async (_id: string, target: FileSystemSyncTarget) =>
        fakeConnection(target),
    } as unknown as StorageClient,
    controller.signal,
    () => {},
    new StorageFreshness()
  );
  try {
    await watcher.finished();
    expect(ensureFileSystem).toHaveBeenCalledWith("logger-attachments", expect.any(AbortSignal));
  } finally {
    controller.abort();
  }
});

it.each(["", "   ", " logger-attachments", "logger-attachments ", 123 as unknown as string])(
  "rejects invalid explicit File System name: %j",
  (name) => {
    const controller = new AbortController();
    expect(() =>
      watchStorageFileSystem(
        { fileSystem: new FakeFileSystem() as unknown as FileSystem, name },
        {} as StorageClient,
        controller.signal,
        () => {},
        new StorageFreshness()
      )
    ).toThrow("File System name");
  }
);

it("parks a terminal metadata failure until a local edit and drops the used checkpoint", async () => {
  const controller = new AbortController();
  const fileSystem = new FakeFileSystem();
  const open = vi.fn(async (_id: string, target: FileSystemSyncTarget) => fakeConnection(target));
  const statuses = vi.fn();
  try {
    const watcher = watchStorageFileSystem(
      { fileSystem: fileSystem as unknown as FileSystem, onStatus: statuses },
      {
        ensureFileSystem: async () => ({ id: "resource" }),
        getFileSystemWatermark: async () => "initial",
        openFileSystemSync: open,
      } as unknown as StorageClient,
      controller.signal,
      () => {},
      new StorageFreshness()
    );
    await watcher.finished();
    open.mockRejectedValueOnce(new StorageOperationError(413, "metadata capacity"));
    fileSystem.listener?.();
    await watcher.finished();
    expect(open).toHaveBeenCalledTimes(2);
    expect(open.mock.calls[1]?.[1]).toEqual({ mode: "metadata", checkpoint });
    expect(statuses).toHaveBeenLastCalledWith({
      status: "error",
      error: expect.objectContaining({ status: 413 }),
    });

    fileSystem.listener?.();
    await watcher.finished();
    expect(open.mock.calls[2]?.[1]).toEqual({ mode: "metadata" });
    expect(statuses).toHaveBeenLastCalledWith({ status: "synced" });
  } finally {
    controller.abort();
  }
});

it("restores the retry budget on a local edit that arrives between retries", async () => {
  vi.useFakeTimers();
  const controller = new AbortController();
  const fileSystem = new FakeFileSystem();
  let attempts = 0;
  const open = vi.fn(async (_id: string, target: FileSystemSyncTarget) => {
    if (++attempts <= 10) throw new StorageOperationError(503, "unavailable");
    return fakeConnection(target);
  });
  const statuses = vi.fn();
  try {
    watchStorageFileSystem(
      { fileSystem: fileSystem as unknown as FileSystem, onStatus: statuses },
      {
        ensureFileSystem: async () => ({ id: "resource" }),
        getFileSystemWatermark: async () => "initial",
        openFileSystemSync: open,
      } as unknown as StorageClient,
      controller.signal,
      () => {},
      new StorageFreshness()
    );
    // Seven of eight retries are spent.
    while (attempts < 7) await vi.advanceTimersByTimeAsync(50);
    fileSystem.listener?.();
    await vi.advanceTimersByTimeAsync(120_000);
    expect(statuses).toHaveBeenLastCalledWith({ status: "synced" });
  } finally {
    controller.abort();
    vi.useRealTimers();
  }
});

it("syncs at the next freshness check after an outage outlasts the retries", async () => {
  vi.useFakeTimers();
  const document = Object.assign(new EventTarget(), { visibilityState: "visible" });
  vi.stubGlobal("document", document);
  const controller = new AbortController();
  const fileSystem = new FakeFileSystem();
  const statuses = vi.fn();
  let online = true;
  const whenOnline = <T>(value: T) => {
    if (!online) throw new StorageOperationError(503, "unavailable");
    return value;
  };
  try {
    watchStorageFileSystem(
      { fileSystem: fileSystem as unknown as FileSystem, onStatus: statuses },
      {
        ensureFileSystem: async () => whenOnline({ id: "resource" }),
        getFileSystemWatermark: async () => whenOnline("initial"),
        openFileSystemSync: async (_id: string, target: FileSystemSyncTarget) =>
          whenOnline(fakeConnection(target)),
      } as unknown as StorageClient,
      controller.signal,
      () => {},
      new StorageFreshness()
    );
    await vi.advanceTimersByTimeAsync(100);
    expect(statuses).toHaveBeenLastCalledWith({ status: "synced" });
    online = false;
    fileSystem.listener?.();
    await vi.advanceTimersByTimeAsync(180_000);
    expect(statuses).toHaveBeenLastCalledWith(expect.objectContaining({ status: "error" }));
    online = true;
    await vi.advanceTimersByTimeAsync(61_000);
    expect(statuses).toHaveBeenLastCalledWith({ status: "synced" });
  } finally {
    controller.abort();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});

it.each([
  ["rejected", 2],
  ["denied", 1],
])("handles a %s File System failure", async (kind, attempts) => {
  vi.useFakeTimers();
  const controller = new AbortController();
  try {
    const open = vi
      .fn()
      .mockRejectedValueOnce(Object.assign(new Error(kind), { kind }))
      .mockImplementation(async (_id: string, target: FileSystemSyncTarget) =>
        fakeConnection(target)
      );
    const watcher = watchStorageFileSystem(
      { fileSystem: new FakeFileSystem() as unknown as FileSystem },
      {
        ensureFileSystem: async () => ({ id: "resource" }),
        getFileSystemWatermark: async () => "initial",
        openFileSystemSync: open,
      } as unknown as StorageClient,
      controller.signal,
      () => {},
      new StorageFreshness()
    );
    await vi.advanceTimersByTimeAsync(60_000);
    await watcher.finished();
    expect(open).toHaveBeenCalledTimes(attempts);
  } finally {
    controller.abort();
    vi.useRealTimers();
  }
});

it("watches freshness again after a round succeeds behind a terminal failure", async () => {
  const controller = new AbortController();
  const fileSystem = new FakeFileSystem();
  let watched: (() => string | undefined) | undefined;
  const open = vi
    .fn()
    .mockImplementationOnce(async () => {
      fileSystem.listener?.();
      throw new StorageOperationError(413, "metadata capacity");
    })
    .mockImplementation(async (_id: string, target: FileSystemSyncTarget) =>
      fakeConnection(target)
    );
  try {
    const watcher = watchStorageFileSystem(
      { fileSystem: fileSystem as unknown as FileSystem },
      {
        ensureFileSystem: async () => ({ id: "resource" }),
        getFileSystemWatermark: async () => "initial",
        openFileSystemSync: open,
      } as unknown as StorageClient,
      controller.signal,
      () => {},
      {
        watch(interest: { id: () => string | undefined }) {
          watched = interest.id;
          return () => {};
        },
        check() {},
      } as unknown as StorageFreshness
    );
    await watcher.finished();
    expect(open).toHaveBeenCalledTimes(2);
    expect(watched?.()).toBe("resource");
  } finally {
    controller.abort();
  }
});
