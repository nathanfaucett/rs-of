import type { FileSystem, SyncTransport } from "@ofsdk/file-system";
import type { FileSystemSyncTarget, StorageClient } from "@ofsdk/storage-client";
import { describe, expect, it, vi } from "vitest";
import { watchStorageFileSystem } from "./storage-fs-sync.js";

class FakeFileSystem {
  entries = new Map<string, { revision: string; hasContent: boolean }>();
  listener: (() => void) | undefined;

  onMetadataChange(listener: () => void) {
    this.listener = listener;
    return () => {
      this.listener = undefined;
    };
  }

  async exchangeMetadata() {}

  async scan() {
    return {
      entries: [...this.entries].map(([path, entry]) => ({
        path,
        meta: { kind: "File" as const, revision: entry.revision },
      })),
    };
  }

  async revision(path: string) {
    const entry = this.entries.get(path);
    if (!entry) throw new Error("missing file");
    return entry.revision;
  }

  async hasContent(path: string) {
    return this.entries.get(path)?.hasContent ?? false;
  }

  async serveFile() {}

  async fetchFileFrom() {}
}

function fakeConnection(): SyncTransport & { close(): void } {
  return {
    async send() {},
    async receive() {
      return Uint8Array.of(0);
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
      async ensureFileSystem() {
        return { id: "resource" };
      },
      async openFileSystemSync(_id: string, target: FileSystemSyncTarget) {
        targets.push(target);
        return fakeConnection();
      },
    } as unknown as StorageClient;
    const controller = new AbortController();
    const watcher = watchStorageFileSystem(
      { fileSystem: fileSystem as unknown as FileSystem },
      client,
      controller.signal,
      () => {}
    );

    await watcher.finished();
    expect(targets).toHaveLength(2);
    expect(targets[1]).toEqual({ mode: "upload", path: "/unchanged" });

    fileSystem.listener?.();
    await watcher.finished();
    expect(targets).toHaveLength(3);
    expect(targets[2]).toEqual({ mode: "metadata" });

    fileSystem.entries.set("/unchanged", { revision: "r2", hasContent: true });
    fileSystem.entries.set("/missing", { revision: "r3", hasContent: false });
    fileSystem.listener?.();
    await watcher.finished();
    expect(targets.slice(3)).toEqual([
      { mode: "metadata" },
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
      .mockResolvedValue(fakeConnection());
    const watcher = watchStorageFileSystem(
      { fileSystem: fileSystem as unknown as FileSystem },
      {
        ensureFileSystem: async () => ({ id: "resource" }),
        openFileSystemSync: open,
      } as unknown as StorageClient,
      controller.signal,
      () => controller.signal.throwIfAborted()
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
