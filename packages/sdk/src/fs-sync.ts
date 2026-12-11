import type { FileSystem, FileSystemFrameTransport } from "@ofsdk/file-system";
import type { SignalingRoom } from "@ofsdk/signaling-client";
import type { PeerApprovals } from "./peer-approvals.js";
import type { PeerConnection } from "./peer-frames.js";
import type { PeerIdentity } from "./peer-identity.js";
import { acceptPeerTransport, openPeerTransport } from "./peer-transport.js";

export type FileSystemSyncStatus =
  | { status: "connecting" | "syncing" | "synced" | "idle" }
  | { status: "error"; error: Error };

export interface FileSystemSyncScope {
  readonly protocol: string;
  readonly kind: string;
  readonly store: string;
  readonly version: number;
}

/**
 * App-supplied approved-peer connections. One ordered connection per peer at a
 * time; the SDK peer transport enforces that per peer.
 */
export interface FileSystemPeer {
  /** Approved remote peer ids to synchronize with. */
  peers(): readonly string[];
  /** Open one ordered frame connection to a peer for an exact scope. */
  connect(peer: string, scope: FileSystemSyncScope, signal: AbortSignal): Promise<PeerConnection>;
}

export interface FileSystemPeerOptions {
  room: () => SignalingRoom | undefined;
  identity: PeerIdentity;
  approvals: PeerApprovals;
}

/**
 * Builds a {@link FileSystemPeer} over approved direct-peer connections. Both
 * endpoints must choose the same `store`; the lower public key opens each
 * connection and the higher one accepts, so both sides stay aligned.
 */
export function fileSystemPeer(options: FileSystemPeerOptions): FileSystemPeer {
  const { room, identity, approvals } = options;
  return {
    peers: () => approvals.list(),
    connect: (peer, scope, signal) => {
      const current = room();
      if (!current || current.closed.aborted)
        return Promise.reject(new Error("Peer room is closed"));
      const base = { room: current, identity, approvals, peer, scope };
      return identity.publicKey < peer
        ? openPeerTransport({ ...base, signal })
        : acceptPeerTransport({ ...base, signal });
    },
  };
}

export interface WatchFileSystemSyncOptions {
  /** scope.store for both the metadata and file-session connections. */
  store: string;
  signal: AbortSignal;
  onStatus: (status: FileSystemSyncStatus) => void;
  /** Called after a round to persist confirmed content revisions per path. */
  persistConfirmed?: (confirmed: ReadonlyMap<string, string>) => void;
  loadConfirmed?: () => ReadonlyMap<string, string>;
}

const METADATA_PROTOCOL = "of/filesystem/metadata";
const FILE_SESSION_PROTOCOL = "of/filesystem/file-session";
const SCOPE_KIND = "filesystem";
const SCOPE_VERSION = 1;
/** Bound one file-session attempt; a peer that never serves leaves content pending. */
const FILE_SESSION_TIMEOUT_MS = 60_000;

/**
 * Attaches an open offline-first FileSystem to approved peers through the
 * generic frame transport. Each round exchanges metadata (the KV snapshot
 * protocol) on a dedicated connection, then pulls missing file content through
 * read-only file sessions on per-path connections. Local content is never
 * deleted on detach, cancellation, or failure; missing content stays pending
 * and is retried on the next round.
 */
export function watchFileSystemSync(
  fileSystem: FileSystem,
  peer: FileSystemPeer,
  options: WatchFileSystemSyncOptions
): { close(): Promise<void>; sync(): void } {
  const { signal, onStatus } = options;
  const store = options.store;
  const events = ["online", "focus", "pageshow"];
  const document = globalThis.document;
  let closed = false;
  let pending = false;
  let running: Promise<void> | undefined;
  const confirmed = new Map<string, string>(options.loadConfirmed?.() ?? []);
  const active = () => !closed && !signal.aborted;
  const report = (status: FileSystemSyncStatus) => {
    if (active()) onStatus(status);
  };
  const persist = () => options.persistConfirmed?.(confirmed);

  async function listFiles(): Promise<string[]> {
    const paths: string[] = [];
    let cursor: string | undefined;
    do {
      const page = await fileSystem.scan("/", cursor, 1000);
      for (const entry of page.entries) if (entry.meta.kind === "File") paths.push(entry.path);
      cursor = page.next;
    } while (cursor);
    return paths.sort();
  }

  async function hasContent(path: string): Promise<boolean> {
    try {
      await fileSystem.read(path);
      return true;
    } catch {
      return false;
    }
  }

  async function syncPeer(remote: string, round: AbortSignal): Promise<number> {
    const metadataScope: FileSystemSyncScope = {
      protocol: METADATA_PROTOCOL,
      kind: SCOPE_KIND,
      store,
      version: SCOPE_VERSION,
    };
    const fileScope = (path: string): FileSystemSyncScope => ({
      protocol: FILE_SESSION_PROTOCOL,
      kind: SCOPE_KIND,
      store: `${store}${path}`,
      version: SCOPE_VERSION,
    });
    const metadata = await peer.connect(remote, metadataScope, round);
    try {
      await fileSystem.exchangeMetadata(remote, metadata as FileSystemFrameTransport);
    } finally {
      metadata.close();
    }
    let missing = 0;
    for (const path of await listFiles()) {
      round.throwIfAborted();
      let revision: string;
      try {
        revision = await fileSystem.revision(path);
      } catch {
        continue;
      }
      if (confirmed.get(path) === revision) continue;
      const attempt = AbortSignal.any([round, AbortSignal.timeout(FILE_SESSION_TIMEOUT_MS)]);
      const connection = await peer.connect(remote, fileScope(path), attempt);
      try {
        if (await hasContent(path)) {
          // The peer fetches when it lacks this revision; a peer that already
          // has it closes or errors, which is fine.
          await fileSystem.serveFile(path, remote, connection as FileSystemFrameTransport);
        } else {
          await fileSystem.fetchFile(path, remote, connection as FileSystemFrameTransport);
        }
        confirmed.set(path, revision);
        persist();
      } catch {
        missing++;
      } finally {
        connection.close();
      }
    }
    return missing;
  }

  async function drain() {
    try {
      while (pending && active()) {
        pending = false;
        try {
          report({ status: "connecting" });
          let missing = 0;
          for (const remote of peer.peers()) {
            if (!active()) break;
            report({ status: "syncing" });
            const roundController = new AbortController();
            const round = AbortSignal.any([
              signal,
              roundController.signal,
              AbortSignal.timeout(300_000),
            ]);
            missing += await syncPeer(remote, round);
            roundController.abort();
          }
          if (missing > 0) {
            report({
              status: "error",
              error: new Error(`${missing} file(s) still pending content from a peer`),
            });
          } else if (!pending) {
            report({ status: "synced" });
          }
        } catch (cause) {
          report({
            status: "error",
            error:
              cause instanceof Error
                ? cause
                : new Error("File System synchronization failed", { cause }),
          });
        }
      }
    } finally {
      running = undefined;
    }
  }

  function wake() {
    if (!active()) return;
    pending = true;
    running ??= Promise.resolve().then(drain);
  }

  function visible() {
    if (document.visibilityState === "visible") wake();
  }

  for (const event of events) globalThis.addEventListener?.(event, wake);
  document?.addEventListener("visibilitychange", visible);
  signal.addEventListener("abort", stop, { once: true });
  if (signal.aborted) stop();
  else wake();

  function stop() {
    if (closed) return;
    closed = true;
    for (const event of events) globalThis.removeEventListener?.(event, wake);
    document?.removeEventListener("visibilitychange", visible);
    signal.removeEventListener("abort", stop);
  }

  return {
    close() {
      stop();
      return running ?? Promise.resolve();
    },
    sync: wake,
  };
}
