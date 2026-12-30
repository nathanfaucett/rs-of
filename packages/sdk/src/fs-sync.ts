import type { FileSystem } from "@ofsdk/file-system";
import type { SignalingRoom } from "@ofsdk/signaling-client";
import type { PeerApprovals } from "./peer-approvals.js";
import type { PeerConnection } from "./peer-frames.js";
import type { PeerIdentity } from "./peer-identity.js";
import { openPeerTransport, watchPeerRequests } from "./peer-transport.js";

export type FileSystemSyncStatus =
  { status: "connecting" | "syncing" | "synced" | "idle" } | { status: "error"; error: Error };

export interface FileSystemSyncScope {
  readonly protocol: string;
  readonly kind: string;
  readonly store: string;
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
  stunServers?: readonly string[];
}

/**
 * Builds a {@link FileSystemPeer} over approved direct-peer connections. Both
 * endpoints must choose the same `store`.
 */
export function fileSystemPeer(options: FileSystemPeerOptions): FileSystemPeer {
  const { room, identity, approvals, stunServers = [] } = options;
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
        stunServers,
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
  /** Shared store for the approved synchronization connection. */
  store: string;
  signal: AbortSignal;
  onStatus: (status: FileSystemSyncStatus) => void;
}

const METADATA_PROTOCOL = "of/filesystem/metadata";
const DONE = Uint8Array.of(0);
const READY = Uint8Array.of(1);
const PATH = 2;
const SCOPE_KIND = "filesystem";
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

function isMarker(frame: Uint8Array, marker: Uint8Array): boolean {
  return frame.length === 1 && frame[0] === marker[0];
}

async function receipt(connection: PeerConnection) {
  if (!isMarker(await connection.receive(), DONE))
    throw Object.assign(new Error("Invalid peer sync receipt"), { kind: "protocol" });
}

async function pullContent(
  fileSystem: FileSystem,
  remote: string,
  cursor: Awaited<ReturnType<FileSystem["openContentCursor"]>>,
  verify: boolean,
  connection: PeerConnection,
  signal: AbortSignal
): Promise<number> {
  let missing = 0;
  let more: boolean | undefined;
  do {
    signal.throwIfAborted();
    const selection = await fileSystem.selectContent(cursor, verify);
    more = selection.more;
    for (const { path, revision, hasContent } of selection.files) {
      signal.throwIfAborted();
      if (hasContent || !(await fileSystem.contentIsCurrent(path, revision))) continue;
      const encoded = encoder.encode(path);
      const request = new Uint8Array(1 + encoded.length);
      request[0] = PATH;
      request.set(encoded, 1);
      await connection.send(request);
      const response = await connection.receive();
      if (isMarker(response, DONE)) {
        missing++;
        continue;
      }
      if (!isMarker(response, READY))
        throw Object.assign(new Error("Invalid peer content response"), { kind: "protocol" });
      await fileSystem.fetchFileFrom(path, remote, connection);
      await connection.send(DONE);
    }
  } while (more);
  await connection.send(DONE);
  await receipt(connection);
  return missing;
}

async function serveContent(
  fileSystem: FileSystem,
  remote: string,
  connection: PeerConnection,
  signal: AbortSignal
) {
  for (;;) {
    signal.throwIfAborted();
    const frame = await connection.receive();
    if (isMarker(frame, DONE)) {
      await connection.send(DONE);
      return;
    }
    if (frame[0] !== PATH)
      throw Object.assign(new Error("Invalid peer content request"), { kind: "protocol" });
    const path = decoder.decode(frame.subarray(1));
    if (!(await fileSystem.hasContent(path))) {
      await connection.send(DONE);
      continue;
    }
    await connection.send(READY);
    let first: Uint8Array | undefined = await connection.receive();
    // Another attachment may have supplied the revision since selection.
    if (isMarker(first, DONE)) continue;
    await fileSystem.serveFile(path, remote, {
      ...connection,
      receive() {
        const frame = first;
        first = undefined;
        return frame ? Promise.resolve(frame) : connection.receive();
      },
    });
    await receipt(connection);
  }
}

/**
 * Both peers must open the same scope to meet. Retry while the other peer
 * is joining or finishing an earlier round.
 */
const ROUND_DELAY_MS = 2_000;
const ROUND_RETRIES = 20;

/**
 * Attaches an open offline-first FileSystem to approved peers through the
 * generic frame transport. Each round exchanges checked KV history, then
 * pulls missing revisions one at a time on the same approved connection.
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
  };
  const events = ["online", "focus", "pageshow"];
  const document = globalThis.document;
  let closed = false;
  let pending = false;
  let retries = 0;
  let changes = 0;
  let running: Promise<void> | undefined;
  type Cursor = Awaited<ReturnType<FileSystem["openContentCursor"]>>;
  const parked = new Set<string>();
  const checkpoints = new Map<string, { cursor: Cursor; verify: boolean }>();
  const active = () => !closed && !signal.aborted;
  const report = (status: FileSystemSyncStatus) => {
    if (active()) onStatus(status);
  };

  async function syncPeer(remote: string, round: AbortSignal): Promise<number> {
    let checkpoint = checkpoints.get(remote);
    if (!checkpoint) {
      checkpoint = { cursor: await fileSystem.openContentCursor(), verify: false };
      checkpoints.set(remote, checkpoint);
    }
    const { cursor, verify } = checkpoint;
    round.throwIfAborted();
    const connection = await peer.connect(remote, metadataScope, round);
    try {
      cursor.begin();
      // An interrupted metadata apply can commit without advancing its change log.
      checkpoint.verify = true;
      await fileSystem.exchangeMetadata(remote, connection, connection.role, cursor);
      checkpoint.verify = verify;
      round.throwIfAborted();

      // Each role takes a turn requesting its missing content. Their checkpoints
      // may differ after a reconnect, so neither side predicts the other's paths.
      const pull = () => pullContent(fileSystem, remote, cursor, verify, connection, round);
      const serve = () => serveContent(fileSystem, remote, connection, round);
      let missing: number;
      if (connection.role === "initiator") {
        missing = await pull();
        await serve();
        await receipt(connection);
      } else {
        await serve();
        missing = await pull();
        // Confirm receipt before the initiator closes the connection.
        await connection.send(DONE);
        const closed = AbortSignal.any([connection.closed, round]);
        if (!closed.aborted) {
          await new Promise<void>((resolve) =>
            closed.addEventListener("abort", () => resolve(), { once: true })
          );
        }
      }

      round.throwIfAborted();
      if (cursor.local_changed()) pending = true;
      else if (!missing) {
        cursor.acknowledge();
        checkpoint.verify = false;
      }
      return missing;
    } catch (cause) {
      if (connection.failure) throw connection.failure;
      if (
        connection.closed.aborted &&
        peer.peers().includes(remote) &&
        cause instanceof Error &&
        "kind" in cause &&
        (cause.kind === "rejected" || cause.kind === "denied")
      ) {
        throw new Error("Peer transport closed", { cause });
      }
      throw cause;
    } finally {
      connection.close();
    }
  }

  function releaseCheckpoints() {
    for (const { cursor } of checkpoints.values()) cursor.free();
    checkpoints.clear();
  }

  async function drain() {
    retries = 0;
    try {
      while (pending && active()) {
        pending = false;
        try {
          const peers = peer.peers();
          for (const remote of parked) {
            if (!peers.includes(remote)) parked.delete(remote);
          }
          for (const [remote, { cursor }] of checkpoints) {
            if (!peers.includes(remote)) {
              cursor.free();
              checkpoints.delete(remote);
            }
          }
          if (peers.length === 0) {
            report({ status: "idle" });
            continue;
          }
          const ready = peers.filter((remote) => !parked.has(remote));
          if (ready.length === 0) continue;
          report({ status: "connecting" });
          let missing = 0;
          let failure: { cause: unknown } | undefined;
          for (const remote of ready) {
            if (!active()) break;
            report({ status: "syncing" });
            const roundController = new AbortController();
            const round = AbortSignal.any([
              signal,
              roundController.signal,
              AbortSignal.timeout(300_000),
            ]);
            const changesBefore = changes;
            try {
              round.throwIfAborted();
              missing += await syncPeer(remote, round);
            } catch (cause) {
              if (
                cause instanceof Error &&
                "kind" in cause &&
                ["limit-exceeded", "protocol", "validation", "denied"].includes(String(cause.kind))
              ) {
                if (changes === changesBefore) parked.add(remote);
                report({
                  status: "error",
                  error: cause instanceof Error ? cause : new Error(String(cause)),
                });
              } else {
                failure ??= { cause };
              }
            } finally {
              roundController.abort();
            }
          }
          if (failure) throw failure.cause;
          if (missing > 0) {
            report({
              status: "error",
              error: new Error(`${missing} file(s) still pending content from a peer`),
            });
          } else if (!pending && parked.size === 0) {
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
      if (!active()) releaseCheckpoints();
    }
  }

  // An external event restores the retry budget, also while a retry waits.
  function wake() {
    if (!active()) return;
    retries = 0;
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
    unwatchLocal = fileSystem.onMetadataChange(() => {
      changes++;
      parked.clear();
      wake();
    });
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
    if (!running) releaseCheckpoints();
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
