import type { FileSystem, SyncTransport } from "@ofsdk/file-system";
import type { FileSystemSyncTarget, StorageClient } from "@ofsdk/storage-client";
import { StorageOperationError } from "@ofsdk/storage-client";
import type { FileSystemSyncStatus } from "./fs-sync.js";
import type { StorageFreshness } from "./storage-freshness.js";
import { syncFailure, waitForSyncRetry } from "./sync-retry.js";

export type AttachFileSystemOptions = {
  fileSystem: FileSystem;
  /** Remote Storage File System name; defaults to `fileSystem.storageName`. */
  name?: string;
  onStatus?: (status: FileSystemSyncStatus) => void;
  /** Called when a live round ends, including after partial progress or failure. */
  onSync?: () => void;
};

const fullBatchSize = 4;
const events = ["online", "focus", "pageshow"];
const done = Uint8Array.of(0);
const isDone = (frame: Uint8Array) => frame.length === 1 && frame[0] === 0;

async function receipt(frames: SyncTransport) {
  if (!isDone(await frames.receive()))
    throw new StorageOperationError(400, "Invalid Storage File System sync receipt");
}

export function assertFileSystemName(name: string | undefined): void {
  if (name !== undefined && (typeof name !== "string" || !name.trim() || name !== name.trim())) {
    throw new Error("File System name must be a trimmed non-empty string");
  }
}

export function watchStorageFileSystem(
  { fileSystem, name, onStatus, onSync }: AttachFileSystemOptions,
  client: StorageClient,
  loginSignal: AbortSignal,
  requireActive: () => void,
  freshness: StorageFreshness
): { finished: () => Promise<void>; verify: () => void } {
  assertFileSystemName(name);
  const lifetime = new AbortController();
  const signal = AbortSignal.any([loginSignal, lifetime.signal]);
  let pending = false;
  let running: Promise<void> | undefined;
  let verifyAll = false;
  let content: Awaited<ReturnType<FileSystem["openContentCursor"]>> | undefined;
  let metadataCheckpoint: string | undefined;
  let resourceId: string | undefined;
  let watermark: string | undefined;
  let parked = false;
  let needsRound = true;
  let retries = 0;
  let detected: string | undefined;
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
    const remoteName = name ?? fileSystem.storageName;
    const { id } = await client.ensureFileSystem(remoteName, attempt());
    requireActive();
    if (resourceId !== id) {
      releaseContent();
      resourceId = id;
      metadataCheckpoint = undefined;
      watermark = undefined;
      detected = undefined;
    }
    // A watermark read after exchange could include remote work this round missed.
    let before = detected ?? watermark;
    if (before === undefined) {
      try {
        before = await client.getFileSystemWatermark(
          id,
          AbortSignal.any([signal, AbortSignal.timeout(15_000)])
        );
      } catch (cause) {
        if (syncFailure(cause) === "access") throw cause;
        // The exchange checks authorization and can proceed without a sample.
      }
    }
    content ??= await fileSystem.openContentCursor();
    const cursor = content;
    requireActive();
    cursor.begin();
    onStatus?.({ status: "syncing" });
    const peer = `storage:${id}`;
    async function session(
      target: FileSystemSyncTarget,
      exchange: (frames: SyncTransport) => Promise<void>,
      sessionSignal = attempt()
    ) {
      requireActive();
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
    const checkpoint = metadataCheckpoint;
    metadataCheckpoint = undefined;
    try {
      await session(
        checkpoint ? { mode: "metadata", checkpoint } : { mode: "metadata" },
        async (frames) => {
          await fileSystem.exchangeMetadata(peer, frames, "initiator", cursor);
          const next = new TextDecoder().decode(await frames.receive());
          if (!/^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(next)) {
            throw new StorageOperationError(400, "Invalid Storage File System metadata checkpoint");
          }
          metadataCheckpoint = next;
        }
      );
    } catch (cause) {
      if (syncFailure(cause) === "transient") metadataCheckpoint = checkpoint;
      // An interrupted metadata apply can commit without advancing its change log.
      verifyAll = true;
      throw cause;
    }

    async function transfer(path: string, hasContent: boolean, batchSignal: AbortSignal) {
      if (hasContent) {
        await session(
          { mode: "upload", path },
          async (frames) => {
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
          },
          batchSignal
        );
      } else {
        await session(
          { mode: "download", path },
          async (frames) => {
            await fileSystem.fetchFileFrom(path, peer, frames);
            await frames.send(done);
          },
          batchSignal
        );
      }
    }

    let failure: { cause: unknown } | undefined;
    let more: boolean | undefined;
    do {
      const selection = await fileSystem.selectContent(cursor, verify);
      const { files, full } = selection;
      more = selection.more;
      requireActive();
      // An edit during metadata exchange may not have reached Storage. Reconcile
      // it before accepting a receipt for a path whose server revision may differ.
      if (cursor.local_changed()) {
        pending = true;
        return false;
      }

      const batchSize = full ? fullBatchSize : 1;
      for (let offset = 0; offset < files.length; offset += batchSize) {
        const batchSignal = attempt();
        const batch = files.slice(offset, offset + batchSize);
        const results = await Promise.allSettled(
          batch.map(async ({ path, revision, hasContent }) => {
            try {
              await transfer(path, hasContent, batchSignal);
            } catch (cause) {
              requireActive();
              const kind = syncFailure(cause);
              if (kind === "access") throw cause;
              if (!(await fileSystem.contentIsCurrent(path, revision))) {
                pending = true;
                return;
              }
              if (!failure || syncFailure(failure.cause) === "transient") failure = { cause };
            }
          })
        );
        for (const result of results) {
          if (result.status === "rejected") throw result.reason;
        }
      }
    } while (more && !failure);
    if (failure) throw failure.cause;
    cursor.acknowledge();
    watermark = before;
    detected = undefined;
    return true;
  }

  async function drain() {
    retries = 0;
    try {
      while (pending && active()) {
        pending = false;
        const verify = verifyAll;
        verifyAll = false;
        try {
          if (await round(verify)) {
            needsRound = false;
            parked = false;
            retries = 0;
            if (active() && !pending) onStatus?.({ status: "synced" });
          } else {
            verifyAll ||= verify;
          }
        } catch (cause) {
          needsRound = true;
          verifyAll ||= verify;
          if (active())
            onStatus?.({
              status: "error",
              error:
                cause instanceof Error ? cause : new Error("File System sync failed", { cause }),
            });
          const kind = syncFailure(cause);
          parked = kind === "capacity" || kind === "protocol" || kind === "validation";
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
    parked = false;
    retries = 0;
    pending = true;
    running ??= Promise.resolve().then(drain);
  }

  function releaseContent() {
    content?.free();
    content = undefined;
  }

  function check() {
    if (!active() || parked || globalThis.document?.visibilityState === "hidden") return;
    // An external event restores the retry budget, also while a retry waits.
    if (running !== undefined) {
      retries = 0;
      return;
    }
    if (needsRound) sync();
    else freshness.check();
  }

  let unwatchRemote: (() => void) | undefined;
  let unwatchLocal: (() => void) | undefined;
  const stop = () => {
    unwatchLocal?.();
    unwatchLocal = undefined;
    unwatchRemote?.();
    unwatchRemote = undefined;
    if (!running) releaseContent();
  };
  try {
    unwatchLocal = fileSystem.onMetadataChange(sync);
    unwatchRemote = freshness.watch({
      kind: "filesystem",
      storage: client,
      id: () => (active() && !running && !parked ? resourceId : undefined),
      changed(revision) {
        // An answer also shows that an outage ended. It can have left local work unsent.
        if (!needsRound && revision === watermark) return;
        detected = revision;
        sync();
      },
      denied(error) {
        onStatus?.({ status: "error", error });
        lifetime.abort();
      },
    });
    if (typeof window !== "undefined") {
      for (const event of events) window.addEventListener(event, check, { signal });
      globalThis.document?.addEventListener("visibilitychange", check, { signal });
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
      metadataCheckpoint = undefined;
      sync();
    },
  };
}
