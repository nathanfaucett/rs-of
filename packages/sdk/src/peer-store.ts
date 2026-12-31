import { parseSignalingUrl } from "@ofsdk/signaling-client";
import { appName } from "./app-names.js";
import { PeerApprovals } from "./peer-approvals.js";
import { hex, isPeerKey, type PeerIdentity } from "./peer-identity.js";

export type AppJson = string | number | boolean | null | AppJson[] | { [key: string]: AppJson };

/** The one Room this app's data synchronizes in on this device. */
export type PeerRoom = Readonly<{
  id: string;
  phrase: string;
  /** Fixed when the Room is bound, so a later default change cannot separate its devices. */
  signalingUrl: string;
  /** Changes with every binding, so a stale tab cannot replace a newer one. */
  revision: string;
  /** What the app chose to sync in this Room. */
  details?: AppJson;
}>;

/** Device settings kept in app-local storage, including any signaling URL credentials. */
export type PeerStoreSettings = Readonly<{
  /** The User's own signaling server, or empty to use the app default. */
  signalingUrl: string;
  room?: PeerRoom;
}>;

const objectStore = "local";

function openDatabase(databaseName: string): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(databaseName, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(objectStore);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function read<T>(store: IDBObjectStore, key: string): Promise<T | undefined> {
  return new Promise((resolve, reject) => {
    const request = store.get(key);
    request.onsuccess = () => resolve(request.result as T | undefined);
    request.onerror = () => reject(request.error);
  });
}

function committed(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onabort = () => reject(tx.error);
  });
}

async function loadIdentity(db: IDBDatabase): Promise<PeerIdentity> {
  const existing = await read<CryptoKeyPair>(
    db.transaction(objectStore).objectStore(objectStore),
    "identity"
  );
  let pair = existing;
  if (!pair) {
    const generated = await crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
    const tx = db.transaction(objectStore, "readwrite");
    const done = committed(tx);
    const store = tx.objectStore(objectStore);
    // Reread under the write lock so simultaneous first launches converge on one key.
    const request = store.get("identity");
    request.onsuccess = () => {
      pair = (request.result as CryptoKeyPair | undefined) ?? generated;
      if (!request.result) store.add(pair, "identity");
    };
    await done;
  }
  if (!pair || pair.privateKey.extractable) throw new Error("Invalid local device identity");
  const { privateKey, publicKey } = pair;
  return Object.freeze({
    publicKey: hex(new Uint8Array(await crypto.subtle.exportKey("raw", publicKey))),
    async sign(message: Uint8Array<ArrayBuffer>) {
      return new Uint8Array(await crypto.subtle.sign("Ed25519", privateKey, message));
    },
  });
}

function parseSettings(value: unknown): PeerStoreSettings {
  if (value === undefined) return Object.freeze({ signalingUrl: "" });
  try {
    const { signalingUrl, room } = value as PeerStoreSettings;
    if (signalingUrl !== "") parseSignalingUrl(signalingUrl);
    if (room === undefined) return Object.freeze({ signalingUrl });
    if (
      !isPeerKey(room.id) ||
      ![room.phrase, room.revision].every((text) => typeof text === "string" && text !== "")
    )
      throw new Error("Invalid Room");
    parseSignalingUrl(room.signalingUrl);
    return Object.freeze({ signalingUrl, room: Object.freeze({ ...room }) });
  } catch (cause) {
    throw new Error("Could not read device settings", { cause });
  }
}

/**
 * One app's browser peer store: one nonextractable device identity, a persistent approvals
 * ACL, and device settings. Other apps on the origin use their own store.
 */
export class BrowserPeerStore {
  readonly identity: PeerIdentity;
  readonly approvals: PeerApprovals;
  readonly #db: IDBDatabase;
  readonly #revocations: BroadcastChannel;
  #settings: PeerStoreSettings;
  #closed: boolean = false;

  private constructor(
    db: IDBDatabase,
    identity: PeerIdentity,
    keys: readonly string[],
    settings: PeerStoreSettings,
    revocations: BroadcastChannel
  ) {
    this.#db = db;
    this.#revocations = revocations;
    this.identity = identity;
    this.#settings = settings;
    this.approvals = new PeerApprovals(identity.publicKey, keys, async (_, { key, approved }) => {
      const tx = db.transaction(objectStore, "readwrite");
      const done = committed(tx);
      const store = tx.objectStore(objectStore);
      const request = store.get("approvals");
      request.onsuccess = () => {
        const saved = new Set((request.result as string[] | undefined) ?? []);
        if (approved) saved.add(key);
        else saved.delete(key);
        store.put([...saved], "approvals");
      };
      await done;
    });
  }

  static async open(appId: string): Promise<BrowserPeerStore> {
    const name = appName(appId, "peer");
    const db = await openDatabase(name);
    const revocations = new BroadcastChannel(name);
    const pending = new Set<string>();
    let store: BrowserPeerStore | undefined;
    revocations.onmessage = ({ data }) => {
      if (typeof data !== "string" || !isPeerKey(data)) return;
      if (!store) pending.add(data);
      else if (data !== store.identity.publicKey) store.approvals.invalidate(data);
    };
    try {
      const identity = await loadIdentity(db);
      const saved = db.transaction(objectStore).objectStore(objectStore);
      const [keys, settings] = await Promise.all([
        read<string[]>(saved, "approvals"),
        read<unknown>(saved, "settings"),
      ]);
      store = new BrowserPeerStore(db, identity, keys ?? [], parseSettings(settings), revocations);
      for (const key of pending) {
        if (key !== identity.publicKey) store.approvals.invalidate(key);
      }
      pending.clear();
      return store;
    } catch (error) {
      revocations.close();
      db.close();
      throw error;
    }
  }

  get settings(): PeerStoreSettings {
    return this.#settings;
  }

  /** Removes a key and fans the revocation out to live tabs, even if the write fails. */
  async removeApproval(key: string): Promise<void> {
    if (!isPeerKey(key) || key === this.identity.publicKey) throw new Error("Invalid Peer key");
    const removed = this.approvals.remove(key);
    if (!this.#closed) this.#revocations.postMessage(key);
    await removed;
  }

  async reloadSettings(): Promise<PeerStoreSettings> {
    const store = this.#db.transaction(objectStore).objectStore(objectStore);
    this.#settings = parseSettings(await read(store, "settings"));
    return this.#settings;
  }

  /**
   * Replaces the settings in one transaction. An error from `change` keeps the saved ones.
   * The caller coordinates other tabs.
   */
  async updateSettings(
    change: (saved: PeerStoreSettings) => PeerStoreSettings
  ): Promise<PeerStoreSettings> {
    const tx = this.#db.transaction(objectStore, "readwrite", { durability: "strict" });
    const done = committed(tx);
    const store = tx.objectStore(objectStore);
    const request = store.get("settings");
    let next: PeerStoreSettings | undefined;
    let failure: { cause: unknown } | undefined;
    request.onsuccess = () => {
      try {
        next = parseSettings(change(parseSettings(request.result)));
        store.put(next, "settings");
      } catch (cause) {
        failure = { cause };
      }
    };
    await done;
    if (failure) throw failure.cause;
    if (!next) throw new Error("Could not save device settings");
    this.#settings = next;
    return next;
  }

  close(): void {
    this.#closed = true;
    this.#revocations.close();
    this.#db.close();
  }
}

const shared = new Map<string, Promise<BrowserPeerStore>>();

/** One shared store per app in this page. */
export function getBrowserPeerStore(appId: string): Promise<BrowserPeerStore> {
  let store = shared.get(appId);
  if (!store) {
    store = BrowserPeerStore.open(appId).catch((error: unknown) => {
      shared.delete(appId);
      throw error;
    });
    shared.set(appId, store);
  }
  return store;
}
