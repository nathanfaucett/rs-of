import type { FileSystem } from "@ofsdk/file-system";
import type { SignalingRoom } from "@ofsdk/signaling-client";
import type { PeerApprovals } from "./peer-approvals.js";
import type { PeerConnection } from "./peer-frames.js";
import type { PeerIdentity } from "./peer-identity.js";
import { openPeerTransport, watchPeerRequests } from "./peer-transport.js";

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
 * App-supplied approved-peer connections. One ordered connection per peer per
 * scope; the SDK peer transport enforces that per peer and scope.
 */
export interface FileSystemPeer {
  /** Approved remote peer ids to synchronize with. */
  peers(): readonly string[];
  /** Open one ordered frame connection to a peer for an exact scope. */
  connect(peer: string, scope: FileSystemSyncScope, signal: AbortSignal): Promise<PeerConnection>;
  /** Optional: subscribe to approved-peer changes so the watcher can wake. */
  watch?(listener: () => void): () => void;
  /** Optional: wake an idle watcher for an approved request in this scope. */
  watchRequests?(scope: FileSystemSyncScope, listener: () => void): () => void;
}

export interface FileSystemPeerOptions {
  room: () => SignalingRoom | undefined;
  /** Subscribe when the room provider can join or replace its room. */
  watchRoom?: (listener: () => void) => () => void;
  identity: PeerIdentity;
  approvals: PeerApprovals;
}

/**
 * Builds a {@link FileSystemPeer} over approved direct-peer connections. Both
 * endpoints must choose the same `store`.
 */
export function fileSystemPeer(options: FileSystemPeerOptions): FileSystemPeer {
  const { room, identity, approvals } = options;
  return {
    peers: () => approvals.list(),
    connect: (peer, scope, signal) => {
      const current = room();
      if (!current || current.closed.aborted)
        return Promise.reject(new Error("Peer room is closed"));
      // Either peer can reach the next scope first. Simultaneous opens let the
      // later peer prompt a new request if the first arrived before it was ready.
      return openPeerTransport({
        room: current,
        identity,
        approvals,
        peer,
        scope,
        signal,
      });
    },
    watch: (listener) => approvals.watch(listener),
    watchRequests(scope, listener) {
      let current: SignalingRoom | undefined;
      let off: (() => void) | undefined;
      const bind = () => {
        const next = room();
        if (next === current) return;
        off?.();
        current = next;
        off = next && watchPeerRequests(next, identity, approvals, scope, listener);
      };
      const unwatch = options.watchRoom?.(bind);
      bind();
      return () => {
        unwatch?.();
        off?.();
      };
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
const METADATA_SCOPE_VERSION = 2;
const FILE_SESSION_PROTOCOL = "of/filesystem/file-session";
/** Application-level close coordination; outside the File System protocols. */
const DONE_MARKER = new Uint8Array([0]);
const SCOPE_KIND = "filesystem";
const SCOPE_VERSION = 1;
/** Bound one file-session attempt; a peer that never serves leaves content pending. */
const FILE_SESSION_TIMEOUT_MS = 60_000;
/**
 * Both peers must open the same scope to meet. Retry while the other peer
 * is joining or finishing an earlier round.
 */
const ROUND_DELAY_MS = 2_000;
const ROUND_RETRIES = 20;

/**
 * Attaches an open offline-first FileSystem to approved peers through the
 * generic frame transport. Each round exchanges checked KV history on a dedicated connection, then pulls missing file content through
 * read-only file sessions on per-path connections. Local content is never
 * deleted on detach, cancellation, or failure; missing content stays pending
 * and is retried on the next round.
 */
export function watchFileSystemSync(
  fileSystem: FileSystem,
  peer: FileSystemPeer,
  options: WatchFileSystemSyncOptions
): { close(): Promise<void> } {
  const { onStatus } = options;
  const lifetime = new AbortController();
  const signal = AbortSignal.any([options.signal, lifetime.signal]);
  const store = options.store;
  const metadataScope: FileSystemSyncScope = {
    protocol: METADATA_PROTOCOL,
    kind: SCOPE_KIND,
    store,
    version: METADATA_SCOPE_VERSION,
  };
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
    // scan lists one directory, not recursively: walk subdirectories too.
    const walk = async (dir: string): Promise<void> => {
      let cursor: string | undefined;
      do {
        const page = await fileSystem.scan(dir, cursor, 1000);
        for (const entry of page.entries) {
          if (entry.meta.kind === "File") paths.push(entry.path);
          else await walk(entry.path);
        }
        cursor = page.next;
      } while (cursor);
    };
    await walk("");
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
    const fileScope = (path: string): FileSystemSyncScope => ({
      protocol: FILE_SESSION_PROTOCOL,
      kind: SCOPE_KIND,
      store: `${store}${path}`,
      version: SCOPE_VERSION,
    });
    const metadata = await peer.connect(remote, metadataScope, round);
    try {
      await fileSystem.exchangeMetadata(remote, metadata, metadata.role);
      // Closing immediately would abort the peer's metadata exchange through
      // the transport's canApply gate. Both sides exchange a done marker
      // after their local exchange finished before either side closes.
      await metadata.send(DONE_MARKER);
      await metadata.receive();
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
      round.throwIfAborted();
      const attempt = AbortSignal.any([round, AbortSignal.timeout(FILE_SESSION_TIMEOUT_MS)]);
      const connection = await peer.connect(remote, fileScope(path), attempt);
      try {
        if (await hasContent(path)) {
          // The fetcher stores content after the last file frame, so wait for
          // its done marker before closing. A fetcher that already has this
          // revision sends done without opening; serve then fails locally,
          // which is not a miss (the fetcher reports its own misses).
          try {
            await fileSystem.serveFile(path, remote, connection);
            await connection.receive();
          } catch {
            // Peer did not need this content, or the session failed locally.
          }
        } else {
          await fileSystem.fetchFile(path, remote, connection);
          await connection.send(DONE_MARKER);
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
    let retries = 0;
    try {
      while (pending && active()) {
        pending = false;
        try {
          const peers = peer.peers();
          if (peers.length === 0) {
            report({ status: "idle" });
            continue;
          }
          report({ status: "connecting" });
          let missing = 0;
          for (const remote of peers) {
            if (!active()) break;
            report({ status: "syncing" });
            const roundController = new AbortController();
            const round = AbortSignal.any([
              signal,
              roundController.signal,
              AbortSignal.timeout(300_000),
            ]);
            try {
              round.throwIfAborted();
              missing += await syncPeer(remote, round);
            } finally {
              roundController.abort();
            }
          }
          if (missing > 0) {
            report({
              status: "error",
              error: new Error(`${missing} file(s) still pending content from a peer`),
            });
          } else if (!pending) {
            report({ status: "synced" });
          }
          retries = 0;
        } catch (cause) {
          report({
            status: "error",
            error:
              cause instanceof Error
                ? cause
                : new Error("File System synchronization failed", { cause }),
          });
          if (!active() || retries >= ROUND_RETRIES) continue;
          retries += 1;
          await new Promise<void>((done) => {
            const timer = setTimeout(done, ROUND_DELAY_MS);
            (timer as { unref?: () => void }).unref?.();
            signal.addEventListener(
              "abort",
              () => {
                clearTimeout(timer);
                done();
              },
              { once: true }
            );
          });
          if (active()) pending = true;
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

  let unwatchPeers: (() => void) | undefined;
  let unwatchRequests: (() => void) | undefined;
  let unwatchLocal: (() => void) | undefined;
  try {
    unwatchPeers = peer.watch?.(wake);
    unwatchRequests = peer.watchRequests?.(metadataScope, () => {
      if (!running) wake();
    });
    unwatchLocal = fileSystem.onMetadataChange(() => wake());
    for (const event of events) globalThis.addEventListener?.(event, wake);
    document?.addEventListener("visibilitychange", visible);
    signal.addEventListener("abort", stop, { once: true });
    if (signal.aborted) stop();
    else wake();
  } catch (cause) {
    stop();
    throw cause;
  }

  function stop() {
    if (closed) return;
    closed = true;
    lifetime.abort();
    unwatchPeers?.();
    unwatchPeers = undefined;
    unwatchRequests?.();
    unwatchRequests = undefined;
    unwatchLocal?.();
    unwatchLocal = undefined;
    for (const event of events) globalThis.removeEventListener?.(event, wake);
    document?.removeEventListener("visibilitychange", visible);
    signal.removeEventListener("abort", stop);
  }

  return {
    close() {
      stop();
      return running ?? Promise.resolve();
    },
  };
}
