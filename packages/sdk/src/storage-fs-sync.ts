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

const fullBatchSize = 4;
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
  let verifyAll = false;
  let content: Awaited<ReturnType<FileSystem["openContentCursor"]>> | undefined;
  let resourceId: string | undefined;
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

  async function round(verify: boolean) {
    onStatus?.({ status: "connecting" });
    const { id } = await client.ensureFileSystem(fileSystem.storageName, attempt());
    requireActive();
    if (resourceId !== id) {
      releaseContent();
      resourceId = id;
    }
    content ??= await fileSystem.openContentCursor();
    const cursor = content;
    requireActive();
    cursor.begin();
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
    try {
      await session({ mode: "metadata" }, async (frames) => {
        await fileSystem.exchangeMetadata(peer, frames, "initiator");
        await receipt(frames);
      });
    } catch (cause) {
      // An interrupted metadata apply can commit without advancing its change log.
      verifyAll = true;
      throw cause;
    }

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

    const { files, full } = await fileSystem.selectContent(cursor, verify);
    requireActive();
    // An edit during metadata exchange may not have reached Storage. Reconcile
    // it before accepting a receipt for a path whose server revision may differ.
    if (cursor.local_changed()) {
      pending = true;
      return false;
    }

    let failure: { cause: unknown } | undefined;
    const batchSize = full ? fullBatchSize : 1;
    for (let offset = 0; offset < files.length; offset += batchSize) {
      const batch = files.slice(offset, offset + batchSize);
      const results = await Promise.allSettled(
        batch.map(async ({ path, revision, hasContent }) => {
          try {
            await transfer(path, hasContent);
          } catch (cause) {
            requireActive();
            const kind = syncFailure(cause);
            if (kind === "access") throw cause;
            if (!(await fileSystem.contentIsCurrent(path, revision))) {
              pending = true;
              return;
            }
            if (!failure || kind === "transient") failure = { cause };
          }
        })
      );
      for (const result of results) {
        if (result.status === "rejected") throw result.reason;
      }
    }
    if (failure) throw failure.cause;
    cursor.acknowledge();
    return true;
  }

  async function drain() {
    let retries = 0;
    try {
      while (pending && active()) {
        pending = false;
        const verify = verifyAll;
        verifyAll = false;
        try {
          if (await round(verify)) {
            retries = 0;
            if (active() && !pending) onStatus?.({ status: "synced" });
          } else {
            verifyAll ||= verify;
          }
        } catch (cause) {
          verifyAll ||= verify;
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
          }
          continue;
        }
        if (active()) onSync?.();
      }
    } finally {
      running = undefined;
      if (!active()) releaseContent();
    }
  }

  function sync() {
    if (!active()) return;
    pending = true;
    running ??= Promise.resolve().then(drain);
  }

  function releaseContent() {
    content?.free();
    content = undefined;
  }

  let unwatchLocal: (() => void) | undefined;
  const stop = () => {
    unwatchLocal?.();
    unwatchLocal = undefined;
    if (!running) releaseContent();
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
