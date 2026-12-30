import { parseSignalingUrl, SignalingRoom } from "@ofsdk/signaling-client";
import type { PeerApprovals } from "./peer-approvals.js";
import type { PeerIdentity } from "./peer-identity.js";
import {
  acceptPeerTransport,
  openPeerTransport,
  type PeerConnection,
  type PeerTransportOptions,
  watchPeerRequests,
} from "./peer-transport.js";

/** Caller-supplied sync scope. The SDK never derives it from Room membership. */
export type DirectSyncScope = PeerTransportOptions["scope"];

export type DirectSyncPeerStatus = Readonly<{
  publicKey: string;
  /** Unverified discovery hint, not an authenticated connection. */
  presence: "recent" | "absent" | "unknown";
  attempt?: "opening" | "listening" | "live";
}>;

export type DirectSyncSignaling = "connecting" | "unreachable";

export type DirectSyncStatus = Readonly<{
  state: "joining" | "joined" | "stopped";
  /** Whether the current Room join reached the signaling server. */
  signaling: DirectSyncSignaling;
  peers: readonly DirectSyncPeerStatus[];
}>;

export interface DirectSyncSessionOptions {
  signalingUrl: string;
  roomId: string;
  identity: PeerIdentity;
  approvals: PeerApprovals;
  scope: DirectSyncScope;
  /** Receives each admitted transport. The owner closes it; a failure closes it here. */
  onTransport: (transport: PeerConnection, peer: string) => void | Promise<void>;
  onStatus?: (status: DirectSyncStatus) => void;
  /** For one-shot owners: start exchanges on changes rather than on transport close. */
  watchChanges?: (wake: () => void) => () => void;
  reconnect?: Readonly<{ initialDelayMs?: number; maxDelayMs?: number }>;
}

export interface DirectSyncSession {
  readonly status: DirectSyncStatus;
  /** Current shared Room, when joined. */
  readonly room: SignalingRoom | undefined;
  watch(listener: (status: DirectSyncStatus) => void): () => void;
  stop(): void;
}

const DEFAULT_INITIAL_DELAY = 500;
const DEFAULT_MAX_DELAY = 8_000;

type Attempt = {
  opening: boolean;
  cancel: AbortController;
  live: PeerConnection | undefined;
};

function scope(value: unknown): value is DirectSyncScope {
  if (typeof value !== "object" || value === null) return false;
  const { protocol, kind, store, version } = value as DirectSyncScope;
  return (
    [protocol, kind, store].every(
      (text) => typeof text === "string" && text.length > 0 && text.length <= 1024
    ) &&
    (version === undefined || (Number.isSafeInteger(version) && version >= 1))
  );
}

/** Start a direct-sync session. The SDK owns the Room; the caller owns the scope and each store. */
export function startDirectSyncSession(options: DirectSyncSessionOptions): DirectSyncSession {
  return new DirectSyncSessionManager(options);
}

class DirectSyncSessionManager implements DirectSyncSession {
  readonly #options: DirectSyncSessionOptions;
  readonly #stop = new AbortController();
  readonly #attempts = new Map<string, Attempt>();
  readonly #watchers = new Set<(status: DirectSyncStatus) => void>();
  #room: SignalingRoom | undefined;
  #signaling: DirectSyncSignaling = "connecting";
  #unwatchRoom: (() => void) | undefined;
  #unwatchAcl: (() => void) | undefined;
  #unwatchChanges: (() => void) | undefined;
  #unwatchRequests: (() => void) | undefined;
  readonly #pending = new Set<string>();
  #joining: Promise<void> | undefined;
  #woken = new AbortController();
  #initialDelay: number;
  #maxDelay: number;
  #delay: number;
  #status: DirectSyncStatus;
  readonly #onOnline = () => {
    if (this.#stop.signal.aborted) return;
    this.#delay = this.#initialDelay;
    this.#woken.abort();
    this.#woken = new AbortController();
    void this.#join();
    this.#wake();
  };

  constructor(options: DirectSyncSessionOptions) {
    parseSignalingUrl(options.signalingUrl);
    if (!/^[0-9a-f]{64}$/.test(options.roomId)) throw new Error("Invalid Room ID");
    if (!scope(options.scope)) throw new Error("Invalid direct-sync scope");
    if (typeof options.onTransport !== "function") throw new Error("Missing transport owner");
    this.#initialDelay = options.reconnect?.initialDelayMs ?? DEFAULT_INITIAL_DELAY;
    this.#maxDelay = options.reconnect?.maxDelayMs ?? DEFAULT_MAX_DELAY;
    if (!(this.#initialDelay > 0) || this.#maxDelay < this.#initialDelay)
      throw new Error("Invalid reconnect delays");
    this.#delay = this.#initialDelay;
    this.#options = options;
    this.#status = this.#snapshot("joining");
    this.#unwatchAcl = options.approvals.watch((keys) => this.#revoked(keys));
    this.#unwatchChanges = options.watchChanges?.(() => this.#wake());
    if (typeof window !== "undefined") window.addEventListener("online", this.#onOnline);
    void this.#join();
  }

  get status(): DirectSyncStatus {
    return this.#status;
  }

  get room(): SignalingRoom | undefined {
    return this.#room;
  }

  watch(listener: (status: DirectSyncStatus) => void): () => void {
    this.#watchers.add(listener);
    listener(this.#status);
    return () => this.#watchers.delete(listener);
  }

  stop(): void {
    if (this.#stop.signal.aborted) return;
    this.#stop.abort();
    this.#unwatchAcl?.();
    this.#unwatchRoom?.();
    this.#unwatchRequests?.();
    this.#unwatchChanges?.();
    this.#room?.close();
    this.#room = undefined;
    if (typeof window !== "undefined") window.removeEventListener("online", this.#onOnline);
    for (const attempt of this.#attempts.values()) attempt.cancel.abort();
    this.#attempts.clear();
    this.#publish();
  }

  #join(): Promise<void> {
    if (this.#stop.signal.aborted) return Promise.resolve();
    this.#joining ??= this.#loop();
    return this.#joining;
  }

  async #loop(): Promise<void> {
    try {
      while (!this.#stop.signal.aborted && !this.#room) {
        try {
          const room = await SignalingRoom.join(
            this.#options.signalingUrl,
            this.#options.roomId,
            { publicKey: this.#options.identity.publicKey },
            this.#stop.signal
          );
          if (this.#stop.signal.aborted || this.#room) {
            room.close();
            return;
          }
          this.#room = room;
          this.#signaling = "connecting";
          this.#delay = this.#initialDelay;
          if (this.#options.watchChanges) {
            const { identity, approvals, scope } = this.#options;
            this.#unwatchRequests = watchPeerRequests(room, identity, approvals, scope, (key) => {
              if (!this.#attempts.has(key)) this.#attempt(room, key);
            });
          }
          this.#unwatchRoom = room.watch(() => this.#wake());
          room.closed.addEventListener("abort", () => this.#lost(), {
            once: true,
          });
          this.#wake();
          this.#publish();
          return;
        } catch {
          if (this.#stop.signal.aborted || this.#room) return;
          // The Room needs the signaling server, so report the failure at once.
          this.#signaling = "unreachable";
          this.#publish();
          await new Promise<void>((resolve) => {
            const done = () => {
              clearTimeout(timer);
              resolve();
            };
            const timer = setTimeout(done, this.#delay);
            (timer as { unref?: () => void }).unref?.();
            const wake = AbortSignal.any([this.#stop.signal, this.#woken.signal]);
            if (wake.aborted) done();
            else wake.addEventListener("abort", done, { once: true });
          });
          this.#delay = Math.min(this.#delay * 2, this.#maxDelay);
        }
      }
    } finally {
      this.#joining = undefined;
    }
  }

  #lost(): void {
    if (!this.#room?.closed.aborted) return;
    this.#room = undefined;
    this.#unwatchRoom?.();
    this.#unwatchRoom = undefined;
    this.#unwatchRequests?.();
    this.#unwatchRequests = undefined;
    this.#publish();
    void this.#join();
  }

  /** Start one attempt per approved Peer. An idle responder waits until canceled. */
  #wake(): void {
    const room = this.#room;
    if (room && !room.closed.aborted && !this.#stop.signal.aborted) {
      const present = new Set(room.peers.map(({ metadata: { publicKey } }) => publicKey));
      for (const key of this.#options.approvals.list()) {
        if (this.#options.watchChanges && !present.has(key)) continue;
        if (this.#options.watchChanges && this.#attempts.has(key)) this.#pending.add(key);
        else this.#attempt(room, key);
      }
    }
    this.#publish();
  }

  #attempt(room: SignalingRoom, key: string, retries = 0): void {
    if (room.closed.aborted || this.#stop.signal.aborted || this.#attempts.has(key)) return;
    if (this.#options.approvals.signal(key).aborted) return;
    const opening = !!this.#options.watchChanges || this.#options.identity.publicKey < key;
    const attempt: Attempt = {
      opening,
      cancel: new AbortController(),
      live: undefined,
    };
    this.#attempts.set(key, attempt);
    this.#publish();
    void this.#exchange(room, key, attempt, retries);
  }

  async #exchange(
    room: SignalingRoom,
    key: string,
    attempt: Attempt,
    retries: number
  ): Promise<void> {
    let failed = false;
    try {
      const transport = await (attempt.opening ? openPeerTransport : acceptPeerTransport)({
        room,
        identity: this.#options.identity,
        approvals: this.#options.approvals,
        peer: key,
        scope: this.#options.scope,
        signal: AbortSignal.any([attempt.cancel.signal, this.#stop.signal]),
      });
      // A late result from a canceled or obsolete open is closed, never handed over.
      if (this.#attempts.get(key) !== attempt || attempt.cancel.signal.aborted) {
        transport.close();
        return;
      }
      attempt.live = transport;
      this.#publish();
      transport.closed.addEventListener(
        "abort",
        () => {
          if (attempt.live === transport) attempt.live = undefined;
          if (!this.#options.watchChanges && this.#attempts.get(key) === attempt) {
            this.#attempts.delete(key);
            this.#wake();
          }
          this.#publish();
        },
        { once: true }
      );
      try {
        await this.#options.onTransport(transport, key);
      } catch {
        failed = true;
        transport.close();
      }
    } catch {
      failed = true;
    } finally {
      if (this.#attempts.get(key) === attempt && !attempt.live) {
        this.#attempts.delete(key);
        if (!this.#options.watchChanges) this.#wake();
        else if (this.#pending.delete(key) && this.#room) this.#attempt(this.#room, key);
        else if (failed && retries < 3 && this.#room === room)
          this.#attempt(room, key, retries + 1);
      }
      this.#publish();
    }
  }

  /** Removal cancels pending opens and active sessions for that key right now. */
  #revoked(keys: readonly string[]): void {
    if (this.#stop.signal.aborted) return;
    const approved = new Set(keys);
    for (const [key, attempt] of this.#attempts) {
      if (!approved.has(key)) {
        this.#attempts.delete(key);
        this.#pending.delete(key);
        attempt.cancel.abort();
      }
    }
    this.#wake();
  }

  #snapshot(state: DirectSyncStatus["state"]): DirectSyncStatus {
    const room = this.#room;
    const present =
      !room || room.closed.aborted
        ? undefined
        : new Set(room.peers.map(({ metadata: { publicKey } }) => publicKey));
    const peers = this.#options.approvals.list().map((publicKey) => {
      const attempt = this.#attempts.get(publicKey);
      return {
        publicKey,
        presence: !present
          ? ("unknown" as const)
          : present.has(publicKey)
            ? ("recent" as const)
            : ("absent" as const),
        attempt: !attempt
          ? undefined
          : attempt.live
            ? ("live" as const)
            : attempt.opening
              ? ("opening" as const)
              : ("listening" as const),
      };
    });
    return Object.freeze({
      state,
      signaling: this.#signaling,
      peers: Object.freeze(peers),
    });
  }

  #publish(): void {
    const room = this.#room;
    const state = this.#stop.signal.aborted
      ? "stopped"
      : room && !room.closed.aborted
        ? "joined"
        : "joining";
    this.#status = this.#snapshot(state);
    for (const listener of this.#watchers) listener(this.#status);
    this.#options.onStatus?.(this.#status);
  }
}
