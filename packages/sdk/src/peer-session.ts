import { parseSignalingUrl, SignalingRoom } from "@ofsdk/signaling-client";
import type { PeerApprovals } from "./peer-approvals.js";
import type { PeerIdentity } from "./peer-identity.js";
import {
  acceptPeerTransport,
  checkStunServers,
  openPeerTransport,
  type PeerConnection,
  type PeerTransportOptions,
  PeerUnreachableError,
  watchPeerRequests,
} from "./peer-transport.js";

/** Caller-supplied sync scope. The SDK never derives it from Room membership. */
export type DirectSyncScope = PeerTransportOptions["scope"];

export type DirectSyncPeerStatus = Readonly<{
  publicKey: string;
  /** Unverified discovery hint, not an authenticated connection. */
  presence: "recent" | "absent" | "unknown";
  attempt?: "opening" | "listening" | "live";
  /** The last attempt found the device, but the networks between them did not connect. */
  blocked: boolean;
}>;

export type DirectSyncSignaling = "connecting" | "unreachable";

export type DirectSyncStatus = Readonly<{
  state: "joining" | "joined" | "stopped";
  /** Whether the current Room join reached the signaling server. */
  signaling: DirectSyncSignaling;
  peers: readonly DirectSyncPeerStatus[];
}>;

/** One store that exchanges over its own transport to each approved Peer. */
export interface DirectSyncChannel {
  scope: DirectSyncScope;
  /** Receives each admitted transport. The owner closes it; a failure closes it here. */
  onTransport: (transport: PeerConnection, peer: string) => void | Promise<void>;
  /** For one-shot owners: start exchanges on changes rather than on transport close. */
  watchChanges?: (wake: () => void) => () => void;
}

export interface DirectSyncSessionOptions {
  signalingUrl: string;
  roomId: string;
  identity: PeerIdentity;
  approvals: PeerApprovals;
  channels: readonly DirectSyncChannel[];
  stunServers?: readonly string[];
  onStatus?: (status: DirectSyncStatus) => void;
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
  channel: DirectSyncChannel;
  key: string;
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

/** Start a direct-sync session. The SDK owns the Room; the caller owns each channel's store. */
export function startDirectSyncSession(options: DirectSyncSessionOptions): DirectSyncSession {
  return new DirectSyncSessionManager(options);
}

class DirectSyncSessionManager implements DirectSyncSession {
  readonly #options: DirectSyncSessionOptions;
  readonly #stop = new AbortController();
  readonly #attempts = new Map<DirectSyncChannel, Map<string, Attempt>>();
  readonly #blocked = new Set<string>();
  readonly #watchers = new Set<(status: DirectSyncStatus) => void>();
  #room: SignalingRoom | undefined;
  #signaling: DirectSyncSignaling = "connecting";
  #unwatchRoom: (() => void) | undefined;
  #unwatchAcl: (() => void) | undefined;
  readonly #unwatchChanges: (() => void)[] = [];
  #unwatchRequests: (() => void)[] = [];
  readonly #pending = new Set<Attempt>();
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
    for (const channel of options.channels) {
      if (!scope(channel.scope)) throw new Error("Invalid direct-sync scope");
      if (typeof channel.onTransport !== "function") throw new Error("Missing transport owner");
      this.#attempts.set(channel, new Map());
    }
    checkStunServers(options.stunServers ?? []);
    this.#initialDelay = options.reconnect?.initialDelayMs ?? DEFAULT_INITIAL_DELAY;
    this.#maxDelay = options.reconnect?.maxDelayMs ?? DEFAULT_MAX_DELAY;
    if (!(this.#initialDelay > 0) || this.#maxDelay < this.#initialDelay)
      throw new Error("Invalid reconnect delays");
    this.#delay = this.#initialDelay;
    this.#options = options;
    this.#status = this.#snapshot("joining");
    this.#unwatchAcl = options.approvals.watch((keys) => this.#revoked(keys));
    for (const channel of options.channels) {
      const unwatch = channel.watchChanges?.(() => this.#wake(channel));
      if (unwatch) this.#unwatchChanges.push(unwatch);
    }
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
    for (const unwatch of [...this.#unwatchRequests, ...this.#unwatchChanges]) unwatch();
    this.#room?.close();
    this.#room = undefined;
    if (typeof window !== "undefined") window.removeEventListener("online", this.#onOnline);
    for (const attempts of this.#attempts.values()) {
      for (const attempt of attempts.values()) attempt.cancel.abort();
      attempts.clear();
    }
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
          const { identity, approvals, channels } = this.#options;
          this.#unwatchRequests = channels
            .filter(({ watchChanges }) => watchChanges)
            .map((channel) =>
              watchPeerRequests(room, identity, approvals, channel.scope, (key) =>
                this.#attempt(room, channel, key)
              )
            );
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
    for (const unwatch of this.#unwatchRequests.splice(0)) unwatch();
    this.#publish();
    void this.#join();
  }

  /** Start one attempt per approved Peer and channel. An idle responder waits until canceled. */
  #wake(...channels: readonly DirectSyncChannel[]): void {
    const room = this.#room;
    if (room && !room.closed.aborted && !this.#stop.signal.aborted) {
      const present = new Set(room.peers.map(({ metadata: { publicKey } }) => publicKey));
      for (const channel of channels.length > 0 ? channels : this.#options.channels) {
        for (const key of this.#options.approvals.list()) {
          if (!channel.watchChanges) this.#attempt(room, channel, key);
          else if (present.has(key)) {
            const running = this.#attempts.get(channel)?.get(key);
            if (running) this.#pending.add(running);
            else this.#attempt(room, channel, key);
          }
        }
      }
    }
    this.#publish();
  }

  #attempt(room: SignalingRoom, channel: DirectSyncChannel, key: string, retries = 0): void {
    const attempts = this.#attempts.get(channel);
    if (!attempts || room.closed.aborted || this.#stop.signal.aborted || attempts.has(key)) return;
    if (this.#options.approvals.signal(key).aborted) return;
    const attempt: Attempt = {
      channel,
      key,
      opening: !!channel.watchChanges || this.#options.identity.publicKey < key,
      cancel: new AbortController(),
      live: undefined,
    };
    attempts.set(key, attempt);
    this.#publish();
    void this.#exchange(room, attempt, retries);
  }

  /** Ends an attempt unless a newer one already replaced it. */
  #finish(attempt: Attempt): boolean {
    const attempts = this.#attempts.get(attempt.channel);
    return attempts?.get(attempt.key) === attempt && attempts.delete(attempt.key);
  }

  async #exchange(room: SignalingRoom, attempt: Attempt, retries: number): Promise<void> {
    const { channel, key } = attempt;
    let failed = false;
    try {
      const transport = await (attempt.opening ? openPeerTransport : acceptPeerTransport)({
        room,
        identity: this.#options.identity,
        approvals: this.#options.approvals,
        peer: key,
        scope: channel.scope,
        signal: AbortSignal.any([attempt.cancel.signal, this.#stop.signal]),
        stunServers: this.#options.stunServers ?? [],
      });
      this.#blocked.delete(key);
      // A late result from a canceled or obsolete open is closed, never handed over.
      if (this.#attempts.get(channel)?.get(key) !== attempt || attempt.cancel.signal.aborted) {
        transport.close();
        return;
      }
      attempt.live = transport;
      this.#publish();
      transport.closed.addEventListener(
        "abort",
        () => {
          if (attempt.live === transport) attempt.live = undefined;
          if (!channel.watchChanges && this.#finish(attempt)) this.#wake(channel);
          this.#publish();
        },
        { once: true }
      );
      try {
        await channel.onTransport(transport, key);
      } catch {
        failed = true;
        transport.close();
      }
    } catch (cause) {
      failed = true;
      if (cause instanceof PeerUnreachableError) this.#blocked.add(key);
    } finally {
      const pending = this.#pending.delete(attempt);
      if (!attempt.live && this.#finish(attempt)) {
        if (!channel.watchChanges) this.#wake(channel);
        else if (pending && this.#room) this.#attempt(this.#room, channel, key);
        else if (failed && retries < 3 && this.#room === room)
          this.#attempt(room, channel, key, retries + 1);
      }
      this.#publish();
    }
  }

  /** Removal cancels pending opens and active sessions for that key right now. */
  #revoked(keys: readonly string[]): void {
    if (this.#stop.signal.aborted) return;
    const approved = new Set(keys);
    for (const attempts of this.#attempts.values()) {
      for (const [key, attempt] of attempts) {
        if (approved.has(key)) continue;
        attempts.delete(key);
        attempt.cancel.abort();
      }
    }
    for (const key of this.#blocked) if (!approved.has(key)) this.#blocked.delete(key);
    this.#wake();
  }

  #snapshot(state: DirectSyncStatus["state"]): DirectSyncStatus {
    const room = this.#room;
    const present =
      !room || room.closed.aborted
        ? undefined
        : new Set(room.peers.map(({ metadata: { publicKey } }) => publicKey));
    const peers = this.#options.approvals.list().map((publicKey) => {
      const running = [...this.#attempts.values()].flatMap((all) => all.get(publicKey) ?? []);
      return {
        publicKey,
        presence: !present
          ? ("unknown" as const)
          : present.has(publicKey)
            ? ("recent" as const)
            : ("absent" as const),
        attempt:
          running.length === 0
            ? undefined
            : running.some(({ live }) => live)
              ? ("live" as const)
              : running.some(({ opening }) => opening)
                ? ("opening" as const)
                : ("listening" as const),
        blocked: this.#blocked.has(publicKey),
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
