import type { FileSystem, SyncTransport } from "@ofsdk/file-system";
import type { FileSystemSyncTarget, StorageClient } from "@ofsdk/storage-client";
import type { FileSystemSyncStatus } from "./fs-sync.js";
import { syncFailure, waitForSyncRetry } from "./sync-retry.js";

export type AttachFileSystemOptions = {
  fileSystem: FileSystem;
  onStatus?: (status: FileSystemSyncStatus) => void;
  /** Called when a live round ends, including after partial progress or failure. */
  onSync?: () => void;
};

const events = ["online", "focus", "pageshow"];
const done = Uint8Array.of(0);
const isDone = (frame: Uint8Array) => frame.length === 1 && frame[0] === 0;

async function receipt(frames: SyncTransport) {
  if (!isDone(await frames.receive())) throw new Error("Invalid Storage File System sync receipt");
}

export function watchStorageFileSystem(
  { fileSystem, onStatus, onSync }: AttachFileSystemOptions,
  client: StorageClient,
  loginSignal: AbortSignal,
  requireActive: () => void
): { finished: () => Promise<void>; verify: () => void } {
  const lifetime = new AbortController();
  const signal = AbortSignal.any([loginSignal, lifetime.signal]);
  let pending = false;
  let running: Promise<void> | undefined;
  let verifyAll = true;
  const confirmed = new Map<string, string>();
  const active = () => {
    try {
      signal.throwIfAborted();
      requireActive();
      return true;
    } catch {
      return false;
    }
  };
  const attempt = () => AbortSignal.any([signal, AbortSignal.timeout(135_000)]);

  async function round() {
    onStatus?.({ status: "connecting" });
    const { id } = await client.ensureFileSystem(fileSystem.storageName, attempt());
    requireActive();
    onStatus?.({ status: "syncing" });
    const peer = `storage:${id}`;
    async function session(
      target: FileSystemSyncTarget,
      exchange: (frames: SyncTransport) => Promise<void>
    ) {
      requireActive();
      const sessionSignal = attempt();
      const connection = await client.openFileSystemSync(id, target, sessionSignal);
      try {
        requireActive();
        await exchange({
          ...connection,
          canApply: () => active() && connection.canApply(),
        });
        requireActive();
      } catch (cause) {
        sessionSignal.throwIfAborted();
        throw connection.failure ?? cause;
      } finally {
        connection.close();
      }
    }
    await session({ mode: "metadata" }, async (frames) => {
      await fileSystem.exchangeMetadata(peer, frames, "initiator");
      await receipt(frames);
    });

    async function transfer(path: string, hasContent: boolean) {
      if (hasContent) {
        await session({ mode: "upload", path }, async (frames) => {
          let first: Uint8Array | undefined = await frames.receive();
          if (isDone(first)) return;
          await fileSystem.serveFile(path, peer, {
            ...frames,
            async receive() {
              const frame = first;
              first = undefined;
              return frame ?? frames.receive();
            },
          });
          await receipt(frames);
        });
      } else {
        await session({ mode: "download", path }, async (frames) => {
          await fileSystem.fetchFileFrom(path, peer, frames);
          await frames.send(done);
        });
      }
    }

    let failure: { cause: unknown } | undefined;
    async function scan(directory: string) {
      let cursor: string | undefined;
      do {
        requireActive();
        const page = await fileSystem.scan(directory, cursor, 1000);
        for (const { path, meta } of page.entries) {
          requireActive();
          if (meta.kind === "Directory") await scan(path);
          else {
            try {
              const revision = await fileSystem.revision(path);
              const hasContent = await fileSystem.hasContent(path);
              if (!verifyAll && hasContent && confirmed.get(path) === revision) continue;
              await transfer(path, hasContent);
              if (
                (await fileSystem.revision(path)) === revision &&
                (await fileSystem.hasContent(path))
              ) {
                confirmed.set(path, revision);
              }
            } catch (cause) {
              requireActive();
              const kind = syncFailure(cause);
              if (kind === "access") throw cause;
              if (!failure || kind === "transient") failure = { cause };
            }
          }
        }
        cursor = page.next;
      } while (cursor);
    }
    await scan("");
    verifyAll = false;
    if (failure) throw failure.cause;
  }

  async function drain() {
    let retries = 0;
    try {
      while (pending && active()) {
        pending = false;
        try {
          await round();
          retries = 0;
          if (active() && !pending) onStatus?.({ status: "synced" });
        } catch (cause) {
          if (active())
            onStatus?.({
              status: "error",
              error:
                cause instanceof Error ? cause : new Error("File System sync failed", { cause }),
            });
          const kind = syncFailure(cause);
          if (active()) onSync?.();
          if (kind === "access") {
            lifetime.abort();
            break;
          }
          const wait = kind === "transient" ? waitForSyncRetry(retries++, signal) : undefined;
          if (wait !== undefined) {
            await wait;
            pending = true;
          } else {
            pending = false;
          }
          continue;
        }
        if (active()) onSync?.();
      }
    } finally {
      running = undefined;
    }
  }

  function sync() {
    if (!active()) return;
    pending = true;
    running ??= Promise.resolve().then(drain);
  }

  let unwatchLocal: (() => void) | undefined;
  const stop = () => {
    unwatchLocal?.();
    unwatchLocal = undefined;
  };
  try {
    unwatchLocal = fileSystem.onMetadataChange(sync);
    if (typeof window !== "undefined") {
      for (const event of events) window.addEventListener(event, sync, { signal });
      globalThis.document?.addEventListener(
        "visibilitychange",
        () => {
          if (document.visibilityState === "visible") sync();
        },
        { signal }
      );
    }
  } catch (cause) {
    stop();
    throw cause;
  }
  signal.addEventListener("abort", stop, { once: true });
  if (signal.aborted) stop();
  sync();
  return {
    finished: () => running ?? Promise.resolve(),
    verify() {
      if (!active()) return;
      verifyAll = true;
      sync();
    },
  };
}
