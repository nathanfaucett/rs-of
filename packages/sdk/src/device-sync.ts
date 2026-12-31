import type { FileSystem } from "@ofsdk/file-system";
import { checkSignalingUrl, parseSignalingUrl } from "@ofsdk/signaling-client";
import type { Database, HistoryRecord } from "@ofsdk/sql";
import { appName } from "./app-names.js";
import { editGroup, openGroup } from "./application-group.js";
import {
  type FileSystemPeer,
  fileSystemPeer,
  type WatchFileSystemSyncOptions,
  watchFileSystemSync,
} from "./fs-sync.js";
import { isPeerKey } from "./peer-identity.js";
import { type PairingInvitation, PeerPairing } from "./peer-pairing.js";
import { createRoomPhrase, deriveRoomId, normalizeRoomPhrase } from "./peer-room-id.js";
import {
  type DirectSyncChannel,
  type DirectSyncPeerStatus,
  type DirectSyncSession,
  startDirectSyncSession,
} from "./peer-session.js";
import {
  type AppJson,
  type BrowserPeerStore,
  getBrowserPeerStore,
  type PeerRoom,
} from "./peer-store.js";
import { checkStunServers, type PeerConnection, PeerUnreachableError } from "./peer-transport.js";

/** The project's public signaling server. It stores nothing and receives no app data. */
export const defaultSignalingUrl = "wss://of.nathanfaucett.com/signaling";

/** Public servers that tell a device its own internet address. */
export const defaultStunServers: readonly string[] = Object.freeze([
  "stun:stun.l.google.com:19302",
  "stun:stun.cloudflare.com:3478",
]);

/** Reads a build setting: unset keeps the public servers, and `none` turns STUN off. */
export function parseStunServers(value: string | undefined): readonly string[] {
  const text = value?.trim();
  if (!text) return defaultStunServers;
  return text === "none" ? [] : checkStunServers(text.split(",").map((url) => url.trim()));
}

const MAX_GREETING_BYTES = 4096;
const WRITER_TIMEOUT = 15_000;
const STORE_NAME = /^[a-z0-9-]+$/;

export type SyncedSqlDatabase = {
  /** Both devices must use the same name. Defaults to `records`. */
  name?: string;
  /** Raise it when older app versions can no longer exchange this data. */
  version?: number;
  database: Database;
  records: readonly HistoryRecord[];
  /** Runs the application's migrations on a private copy of older peer history. */
  migrate?: (remote: Database) => Promise<unknown>;
  validate?: (stage: Database) => Promise<unknown>;
  /**
   * Exchanges one small JSON message in each direction before the history. The device is
   * approved, but the SDK does not validate its message. Both devices must use a greeting.
   */
  greeting?: Readonly<{
    offer(): Promise<AppJson>;
    receive(value: AppJson): Promise<void>;
  }>;
  onSync?: () => void;
};

export type SyncedFileSystem = {
  /** Both devices must use the same name. Defaults to `files`. */
  name?: string;
  /** A function opens it separately, so a failure does not stop the other stores. */
  fileSystem: FileSystem | (() => Promise<FileSystem>);
  /** Runs after each round, including one that received only some files. */
  onSync?: () => void;
};

export type SyncedStores = {
  sql?: readonly SyncedSqlDatabase[];
  files?: readonly SyncedFileSystem[];
  /** Runs after every exchange with these stores has settled. */
  close?: () => void | Promise<void>;
};

export type BindRequest = Readonly<{
  /** This device creates the Room, so its data is the first in it. */
  created: boolean;
  /** The binding that this one replaces. */
  current: PeerRoom | undefined;
  details: AppJson | undefined;
}>;

export type DeviceSyncOptions = SyncedStores & {
  /**
   * The signaling server when the User saved none. An empty URL requires the User to
   * enter one. A function is read each time, for a server that the User can change.
   */
  signalingUrl?: string | (() => string);
  /** Replaces the public STUN servers. An empty list limits sync to one network. */
  stunServers?: readonly string[];
  /** Opens the stores for a bound Room. Use it when they depend on the app's state. */
  open?: (room: PeerRoom, signal: AbortSignal) => Promise<SyncedStores>;
  /**
   * Decides what a new Room syncs, before the binding is saved. The result is kept in
   * `room.details`. An error refuses the Room.
   */
  bind?: (request: BindRequest) => Promise<AppJson | undefined>;
  /**
   * Runs while no Room is bound, until the signal aborts. A Room starts only after it
   * settles in every tab, so other synchronization of the same stores can stop here.
   */
  unpaired?: (signal: AbortSignal) => Promise<void>;
};

export type StoreSyncStatus = Readonly<{
  name: string;
  kind: "sql" | "files";
  state: "idle" | "connecting" | "syncing" | "synced" | "error";
  error?: Error;
}>;

export type DeviceSyncStatus = Readonly<{
  /**
   * `loading` before the saved binding is read; `off` without a Room. `signaling`: the
   * signaling server does not answer. `blocked`: a device was found, but the networks
   * between the devices did not connect.
   */
  state:
    | "loading"
    | "off"
    | "idle"
    | "connecting"
    | "syncing"
    | "synced"
    | "blocked"
    | "signaling"
    | "error";
  room: PeerRoom | undefined;
  /** Approved devices. Presence is an unverified discovery hint. */
  devices: readonly DirectSyncPeerStatus[];
  /** The stores in this Room, each with its own result. */
  stores: readonly StoreSyncStatus[];
  /** Why sync could not start. `refresh()` retries it. */
  error: Error | undefined;
  /** The signaling server in use, including any credentials. */
  signalingUrl: string;
  /** Whether that server is the app default. */
  defaultSignaling: boolean;
}>;

export type RoomOptions = {
  /** The app's choice for `bind`. */
  details?: AppJson;
  /** Replaces this binding revision. Without it, a bound Room refuses the change. */
  replace?: string | undefined;
};

export type PairingOptions = { deviceName?: string; signal?: AbortSignal };

export type AcceptOptions = PairingOptions &
  Pick<RoomOptions, "details"> & {
    /** Asks the User before the invitation replaces another Room. */
    confirmReplace?: () => Promise<boolean>;
  };

function asError(cause: unknown, message: string): Error {
  return cause instanceof Error ? cause : new Error(message, { cause });
}

function aborted(signal: AbortSignal): Promise<void> {
  if (signal.aborted) return Promise.resolve();
  return new Promise((resolve) =>
    signal.addEventListener("abort", () => resolve(), { once: true })
  );
}

function combine(
  session: DirectSyncSession,
  stores: readonly StoreSyncStatus[],
  devices: readonly DirectSyncPeerStatus[]
): DeviceSyncStatus["state"] {
  const { signaling, state } = session.status;
  const has = (wanted: StoreSyncStatus["state"]) => stores.some(({ state }) => state === wanted);
  if (signaling === "unreachable") return "signaling";
  if (state === "joining") return "connecting";
  if (devices.some(({ blocked, presence }) => blocked && presence === "recent")) return "blocked";
  for (const wanted of ["error", "syncing", "connecting"] as const) if (has(wanted)) return wanted;
  return stores.length > 0 && stores.every(({ state }) => state === "synced") ? "synced" : "idle";
}

/**
 * Syncs one app's stores between a User's approved devices. It owns the saved Room binding,
 * membership, connections, retries, and tab coordination; the app owns its stores.
 */
export class DeviceSync {
  readonly appId: string;
  readonly #options: DeviceSyncOptions;
  readonly #defaultSignalingUrl: () => string;
  readonly #stunServers: readonly string[];
  /** Tabs run under this lock in shared mode; a binding change takes it exclusively. */
  readonly #lock: string;
  readonly #tabs: BroadcastChannel;
  readonly #watchers = new Set<(status: DeviceSyncStatus) => void>();
  #status: DeviceSyncStatus;
  #run = new AbortController();
  #active: Promise<void> | undefined;
  #stopped: boolean = false;

  constructor(appId: string, options: DeviceSyncOptions) {
    const { signalingUrl = defaultSignalingUrl, stunServers = defaultStunServers } = options;
    this.appId = appId;
    this.#options = options;
    this.#defaultSignalingUrl =
      typeof signalingUrl === "string" ? () => signalingUrl : signalingUrl;
    this.#stunServers = checkStunServers(stunServers);
    this.#lock = appName(this.appId, "sync");
    this.#tabs = new BroadcastChannel(this.#lock);
    this.#tabs.onmessage = () => this.#start();
    this.#status = Object.freeze({
      state: "loading",
      room: undefined,
      devices: [],
      stores: [],
      error: undefined,
      signalingUrl: "",
      defaultSignaling: true,
    });
    this.#start();
  }

  get status(): DeviceSyncStatus {
    return this.#status;
  }

  watch(listener: (status: DeviceSyncStatus) => void): () => void {
    this.#watchers.add(listener);
    listener(this.#status);
    return () => this.#watchers.delete(listener);
  }

  /** The saved Room binding, read from storage. */
  async room(): Promise<PeerRoom | undefined> {
    return (await (await this.#store()).reloadSettings()).room;
  }

  /** Stops the current run in this tab and starts again from the saved binding. */
  refresh(): void {
    this.#start();
  }

  /** Resolves after every exchange in this tab has settled. */
  async stop(): Promise<void> {
    this.#stopped = true;
    this.#tabs.close();
    this.#run.abort();
    await this.#active;
  }

  /** Starts a new Room with a new private phrase. */
  createRoom(options: RoomOptions = {}): Promise<PeerRoom> {
    return this.#bind(createRoomPhrase(), true, options);
  }

  /** Joins the Room of another device by its phrase. The devices still need approval. */
  joinRoom(phrase: string, options: RoomOptions = {}): Promise<PeerRoom> {
    return this.#bind(phrase, false, options);
  }

  /** Turns device sync off. Local data and approvals stay. */
  leaveRoom(revision: string): Promise<void> {
    return this.#change(async (store) => {
      await store.updateSettings(({ signalingUrl, room }) => {
        this.#requireRevision(room, revision);
        return { signalingUrl };
      });
    });
  }

  /** Uses another signaling server, or the app default without a URL. */
  async useSignalingServer(url?: string): Promise<void> {
    const next = url ?? this.#defaultSignalingUrl();
    await this.checkSignaling(next);
    await this.#change(async (store) => {
      await store.updateSettings(({ room }) => ({
        signalingUrl: url ?? "",
        ...(room ? { room: { ...room, signalingUrl: next } } : {}),
      }));
    });
  }

  /** Rejects when the signaling server does not answer. */
  async checkSignaling(url: string = this.#status.signalingUrl): Promise<void> {
    parseSignalingUrl(url);
    try {
      await checkSignalingUrl(url);
    } catch (cause) {
      throw new Error("The signaling server did not answer.", { cause });
    }
  }

  /** Offers this device's Room to one other device. */
  async invite({ deviceName, signal }: PairingOptions = {}): Promise<PeerPairing> {
    const store = await this.#store();
    const { room } = await store.reloadSettings();
    if (!room) throw new Error("Turn on device sync before adding a device.");
    return PeerPairing.invite({
      identity: store.identity,
      admit: (key) => this.#membership(key, "add", room.revision),
      signalingUrl: room.signalingUrl,
      phrase: room.phrase,
      ...(deviceName === undefined ? {} : { deviceName }),
      ...(signal === undefined ? {} : { signal }),
    });
  }

  /** Answers an invitation, then joins its Room on its signaling server. */
  async accept(
    invitation: PairingInvitation,
    { deviceName, signal, details, confirmReplace }: AcceptOptions = {}
  ): Promise<PeerPairing> {
    const store = await this.#store();
    if (invitation.publicKey === store.identity.publicKey)
      throw new Error("This invitation is from this browser profile. Open it on another device.");
    return PeerPairing.request(
      {
        identity: store.identity,
        admit: (key) => this.#membership(key, "add"),
        ...(deviceName === undefined ? {} : { deviceName }),
        ...(signal === undefined ? {} : { signal }),
        adopt: async (phrase) => {
          const { room } = await store.reloadSettings();
          const replaces = room !== undefined && room.id !== (await deriveRoomId(phrase));
          if (replaces && !(await confirmReplace?.())) return false;
          if (signal?.aborted) return false;
          await this.#bind(phrase, false, {
            ...(details === undefined ? {} : { details }),
            replace: room?.revision,
            signalingUrl: invitation.signalingUrl,
          });
          return true;
        },
      },
      invitation
    );
  }

  /** The key that other devices approve for this one. */
  async deviceId(): Promise<string> {
    return (await this.#store()).identity.publicKey;
  }

  async #membership(key: string, action: "add" | "remove", revision?: string) {
    if (this.#stopped) throw new Error("Device sync has stopped.");
    const store = await this.#store();
    const bootstrap = await navigator.locks.request(this.#lock, { mode: "shared" }, async () => {
      const { room } = await store.reloadSettings();
      if (!room || (revision && room.revision !== revision))
        throw new Error("Device group changed");
      const self = store.identity.publicKey;
      if (key === self || !isPeerKey(key)) throw new Error("Invalid Peer key");
      if (await editGroup(this.appId, room, self, key, action)) return;
      return room.revision;
    });
    if (!bootstrap) return;
    await this.#change(async (store) => {
      const { room } = await store.reloadSettings();
      if (!room || room.revision !== bootstrap) throw new Error("Device group changed");
      if (await editGroup(this.appId, room, store.identity.publicKey, key, action)) return;
      if (room.inviter && room.inviter !== key) throw new Error("Waiting for the group invitation");
      await store.updateSettings((saved) => ({
        ...saved,
        room: { ...room, inviter: action === "add" ? key : undefined },
      }));
    });
  }

  /** Confirm a manually compared key for this group. */
  async approveDevice(publicKey: string): Promise<void> {
    await this.#membership(publicKey, "add");
  }

  /** Ends the approval now, in every tab. An error means that the removal may not last. */
  async removeDevice(publicKey: string): Promise<void> {
    await this.#membership(publicKey, "remove");
  }

  #store(): Promise<BrowserPeerStore> {
    return getBrowserPeerStore(this.appId);
  }

  #requireRevision(room: PeerRoom | undefined, revision: string | undefined): void {
    if (room?.revision !== revision)
      throw new Error(
        room && revision === undefined
          ? "This device already syncs in another Room."
          : "Device sync changed in another tab. Check it and try again."
      );
  }

  async #bind(
    words: string,
    created: boolean,
    { details, replace, signalingUrl }: RoomOptions & { signalingUrl?: string }
  ): Promise<PeerRoom> {
    const phrase = normalizeRoomPhrase(words);
    const id = await deriveRoomId(phrase);
    return this.#change(async (store) => {
      const settings = await store.reloadSettings();
      const { room: current } = settings;
      if (current?.id === id && (!signalingUrl || current.signalingUrl === signalingUrl))
        return current;
      if (current?.id !== id) this.#requireRevision(current, replace);
      const url = signalingUrl ?? (settings.signalingUrl || this.#defaultSignalingUrl());
      if (!url) throw new Error("Set a signaling server first.");
      const chosen =
        current?.id === id
          ? current.details
          : this.#options.bind
            ? await this.#options.bind({ created, current, details })
            : details;
      const room: PeerRoom = {
        id,
        phrase,
        signalingUrl: url,
        revision: current?.id === id ? current.revision : crypto.randomUUID(),
        ...(current?.id === id && current.inviter ? { inviter: current.inviter } : {}),
        ...(chosen === undefined ? {} : { details: chosen }),
      };
      if (created)
        await editGroup(
          this.appId,
          room,
          store.identity.publicKey,
          store.identity.publicKey,
          "create"
        );
      await store.updateSettings((saved) => {
        this.#requireRevision(saved.room, current?.revision);
        return { signalingUrl: saved.signalingUrl, room };
      });
      return room;
    });
  }

  /** Changes the binding while no tab runs an exchange, then restarts every tab. */
  async #change<T>(change: (store: BrowserPeerStore) => Promise<T>): Promise<T> {
    if (this.#stopped) throw new Error("Device sync has stopped.");
    const store = await this.#store();
    // Queue the writer first. Other tabs and this one line up behind it in shared mode.
    const writer = navigator.locks.request(
      this.#lock,
      { signal: AbortSignal.timeout(WRITER_TIMEOUT) },
      () => change(store)
    );
    this.#start();
    this.#tabs.postMessage("refresh");
    try {
      return await writer;
    } catch (cause) {
      if (cause instanceof DOMException && cause.name === "TimeoutError")
        throw new Error(
          "Device sync is still active in another tab. Close the other tabs of this app and retry.",
          { cause }
        );
      throw cause;
    }
  }

  #start(): void {
    if (this.#stopped) return;
    this.#run.abort();
    const run = new AbortController();
    this.#run = run;
    void navigator.locks
      .request(this.#lock, { mode: "shared", signal: run.signal }, async () => {
        await this.#active;
        if (run.signal.aborted) return;
        this.#active = this.#sync(run.signal);
        await this.#active;
      })
      .catch((cause: unknown) => {
        if (!run.signal.aborted) this.#fail(cause);
      });
  }

  #fail(cause: unknown): void {
    this.#publish({ state: "error", error: asError(cause, "Could not start device sync") });
  }

  async #sync(signal: AbortSignal): Promise<void> {
    try {
      const store = await this.#store();
      const { room, signalingUrl } = await store.reloadSettings();
      if (signal.aborted) return;
      const fallback = this.#defaultSignalingUrl();
      const active = room?.signalingUrl ?? (signalingUrl || fallback);
      this.#publish({
        state: room ? "connecting" : "off",
        room,
        stores: [],
        error: undefined,
        signalingUrl: active,
        defaultSignaling: active === fallback,
      });
      if (room) await this.#syncRoom(store, room, signal);
      else await this.#idle(signal);
    } catch (cause) {
      if (!signal.aborted) this.#fail(cause);
    }
  }

  async #idle(signal: AbortSignal): Promise<void> {
    this.#publish({ devices: [] });
    await this.#options.unpaired?.(signal);
    await aborted(signal);
  }

  async #syncRoom(store: BrowserPeerStore, room: PeerRoom, signal: AbortSignal): Promise<void> {
    const stores = this.#options.open ? await this.#options.open(room, signal) : this.#options;
    const group = await openGroup(this.appId, room, store.identity.publicKey).catch(
      async (error) => {
        await stores.close?.();
        throw error;
      }
    );
    const exchanges = new Set<Promise<void>>();
    const statuses = new Map<string, StoreSyncStatus>();
    const unreachable = new Set<string>();
    const stopFiles = new AbortController();
    let session: DirectSyncSession | undefined;
    let files: Promise<void>[] = [];
    let unwatch: (() => void) | undefined;
    const publish = () => {
      if (signal.aborted || !session) return;
      const devices = session.status.peers.map((peer) =>
        unreachable.has(peer.publicKey) ? { ...peer, blocked: true } : peer
      );
      const all = [...statuses.values()];
      this.#publish({ state: combine(session, all, devices), devices, stores: all });
    };
    const report = (
      kind: StoreSyncStatus["kind"],
      name: string,
      state: StoreSyncStatus["state"],
      error?: Error
    ) => {
      statuses.set(
        `${kind}:${name}`,
        Object.freeze({ kind, name, state, ...(error ? { error } : {}) })
      );
      publish();
    };
    const register = (kind: StoreSyncStatus["kind"], name: string) => {
      if (!STORE_NAME.test(name) || statuses.has(`${kind}:${name}`))
        throw new Error("Each synced store needs its own name");
      report(kind, name, "idle");
      return name;
    };
    try {
      signal.throwIfAborted();
      const channels = (stores.sql ?? []).map((entry): DirectSyncChannel => {
        const name = register("sql", entry.name ?? "records");
        const scope = {
          protocol: `of/${this.appId}/${name}`,
          kind: "sql",
          store: room.id,
          version: entry.version ?? 1,
        };
        let running = 0;
        let failure: Error | undefined;
        return {
          scope,
          watchChanges: (wake) => entry.database.onCommit(wake),
          onTransport: (transport, peer) => {
            const exchange = (async () => {
              if (running++ === 0) failure = undefined;
              report("sql", name, "syncing");
              try {
                await group.beforeData(transport, peer);
                await exchangeSql(entry, transport, peer, scope);
                entry.onSync?.();
              } catch (cause) {
                failure = asError(cause, "SQL synchronization failed");
                throw cause;
              } finally {
                transport.close();
                running--;
                if (running === 0) report("sql", name, failure ? "error" : "synced", failure);
              }
            })();
            exchanges.add(exchange);
            return exchange.finally(() => exchanges.delete(exchange));
          },
        };
      });
      channels.unshift({
        scope: { protocol: "of/device-group", kind: "sql", store: room.id, version: 1 },
        watchChanges: group.watchChanges,
        onTransport(transport, key) {
          const exchange = group.exchange(transport, key);
          exchanges.add(exchange);
          return exchange.finally(() => {
            transport.close();
            exchanges.delete(exchange);
          });
        },
      });
      const current = startDirectSyncSession({
        signalingUrl: room.signalingUrl,
        roomId: room.id,
        identity: store.identity,
        approvals: group.peers,
        stunServers: this.#stunServers,
        channels,
      });
      session = current;
      const peer = trackUnreachable(
        fileSystemPeer({
          room: () => current.room,
          watchRoom: (listener) => current.watch(listener),
          identity: store.identity,
          approvals: group.peers,
          stunServers: this.#stunServers,
        }),
        unreachable,
        group.beforeData
      );
      files = (stores.files ?? []).map((entry) => {
        const name = register("files", entry.name ?? "files");
        return this.#syncFiles(
          entry,
          peer,
          {
            store: `${this.appId}/${name}/${room.id}`,
            signal: stopFiles.signal,
            onStatus: (next) => {
              // A round without another device in the Room is waiting, not failing.
              const present = current.status.peers.some(({ presence }) => presence === "recent");
              if (next.status !== "synced" && !present) report("files", name, "idle");
              else if (next.status === "error") report("files", name, "error", next.error);
              else report("files", name, next.status);
              if (next.status === "synced" || next.status === "error") entry.onSync?.();
            },
          },
          (error) => report("files", name, "error", error)
        );
      });
      unwatch = current.watch(publish);
      await aborted(signal);
    } finally {
      // Close transports first. The lock is held until every exchange has settled.
      unwatch?.();
      session?.stop();
      stopFiles.abort();
      await Promise.allSettled([...files, ...exchanges]);
      await group.close();
      await stores.close?.();
    }
  }

  /** Runs until the signal aborts and every transfer has settled. */
  async #syncFiles(
    { fileSystem }: SyncedFileSystem,
    peer: FileSystemPeer,
    options: WatchFileSystemSyncOptions,
    openFailed: (error: Error) => void
  ): Promise<void> {
    const { signal } = options;
    let watch: ReturnType<typeof watchFileSystemSync>;
    try {
      const opened =
        typeof fileSystem === "function"
          ? ((await Promise.race([fileSystem(), aborted(signal)])) ?? undefined)
          : fileSystem;
      if (!opened || signal.aborted) return;
      watch = watchFileSystemSync(opened, peer, options);
    } catch (cause) {
      if (!signal.aborted) openFailed(asError(cause, "Could not open the files"));
      return;
    }
    await aborted(signal);
    await watch.close();
  }

  #publish(next: Partial<DeviceSyncStatus>): void {
    this.#status = Object.freeze({ ...this.#status, ...next });
    for (const listener of this.#watchers) listener(this.#status);
  }
}

async function exchangeSql(
  { database, greeting, records, migrate, validate }: SyncedSqlDatabase,
  transport: PeerConnection,
  peerKey: string,
  { protocol, version, store }: { protocol: string; version: number; store: string }
): Promise<void> {
  transport.closed.throwIfAborted();
  if (greeting) {
    const offer = new TextEncoder().encode(JSON.stringify(await greeting.offer()));
    if (offer.byteLength > MAX_GREETING_BYTES) throw new Error("The first message is too large");
    await transport.send(offer);
    const frame = await transport.receive();
    if (frame.byteLength > MAX_GREETING_BYTES) throw new Error("Invalid first message");
    const text = new TextDecoder("utf-8", { fatal: true }).decode(frame);
    transport.closed.throwIfAborted();
    await greeting.receive(JSON.parse(text) as AppJson);
    transport.closed.throwIfAborted();
  }
  await database.syncDirectReplica(transport, {
    scope: `${protocol}/v${version}/${store}`,
    peerKey,
    records,
    ...(migrate && { migrate }),
    validate: validate ?? (async () => {}),
  });
}

/** Remembers the devices that files could not reach, until one connection works. */
function trackUnreachable(
  peer: FileSystemPeer,
  unreachable: Set<string>,
  check: (connection: PeerConnection, key: string) => Promise<void>
): FileSystemPeer {
  return {
    ...peer,
    async connect(remote, scope, signal) {
      try {
        const connection = await peer.connect(remote, scope, signal);
        try {
          await check(connection, remote);
        } catch (error) {
          connection.close();
          throw error;
        }
        unreachable.delete(remote);
        return connection;
      } catch (cause) {
        if (cause instanceof PeerUnreachableError) unreachable.add(remote);
        throw cause;
      }
    },
  };
}
