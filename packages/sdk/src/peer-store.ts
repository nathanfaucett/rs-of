import { PeerApprovals } from "./peer-approvals.js";
import { hex, isPeerKey, type PeerIdentity } from "./peer-identity.js";

/** Device settings kept in origin-local storage, including any signaling URL credentials. */
export type PeerStoreSettings = Readonly<{
  signalingUrl: string;
  roomId: string;
}>;

const databaseName = "ofsdk-peer-store";
const objectStore = "local";
const revocationsChannel = "ofsdk-peer-store-revocations";

function openDatabase(): Promise<IDBDatabase> {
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

function checkSettings(settings: PeerStoreSettings): PeerStoreSettings {
  const { roomId, signalingUrl } = settings;
  if (typeof roomId !== "string" || typeof signalingUrl !== "string")
    throw new Error("Invalid device settings");
  if (roomId !== "" && !isPeerKey(roomId)) throw new Error("Invalid device settings");
  if (signalingUrl !== "") {
    let url: URL;
    try {
      url = new URL(signalingUrl);
    } catch {
      throw new Error("Invalid device settings");
    }
    if (
      !["https:", "http:", "wss:", "ws:"].includes(url.protocol) ||
      Boolean(url.username) !== Boolean(url.password)
    )
      throw new Error("Invalid device settings");
  }
  return Object.freeze({ roomId, signalingUrl });
}

function parseSettings(value: unknown): PeerStoreSettings {
  if (value === undefined) return Object.freeze({ roomId: "", signalingUrl: "" });
  if (typeof value !== "object" || value === null)
    throw new Error("Could not read device settings");
  const { roomId, signalingUrl } = value as Record<string, unknown>;
  if (typeof roomId !== "string" || typeof signalingUrl !== "string")
    throw new Error("Could not read device settings");
  return checkSettings({ roomId, signalingUrl });
}

/**
 * The origin-local browser peer store: one nonextractable device identity, a persistent
 * approvals ACL, and device settings, shared by every consumer on the origin.
 */
export class BrowserPeerStore {
  readonly identity: PeerIdentity;
  readonly approvals: PeerApprovals;
  readonly #db: IDBDatabase;
  readonly #revocations: BroadcastChannel;
  readonly #watchers = new Set<(settings: PeerStoreSettings) => void>();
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

  static async open(): Promise<BrowserPeerStore> {
    const db = await openDatabase();
    const revocations = new BroadcastChannel(revocationsChannel);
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

  watchSettings(listener: (settings: PeerStoreSettings) => void): () => void {
    this.#watchers.add(listener);
    listener(this.#settings);
    return () => this.#watchers.delete(listener);
  }

  watchApprovals(listener: (keys: readonly string[]) => void): () => void {
    return this.approvals.watch(listener);
  }

  addApproval(key: string): Promise<void> {
    return this.approvals.add(key);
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
    const next = parseSettings(await read(store, "settings"));
    this.#publishSettings(next);
    return next;
  }

  async saveSettings(settings: PeerStoreSettings): Promise<void> {
    const next = checkSettings(settings);
    const tx = this.#db.transaction(objectStore, "readwrite");
    const done = committed(tx);
    tx.objectStore(objectStore).put(next, "settings");
    await done;
    this.#publishSettings(next);
  }

  #publishSettings(next: PeerStoreSettings): void {
    this.#settings = next;
    for (const listener of this.#watchers) listener(next);
  }

  close(): void {
    this.#closed = true;
    this.#revocations.close();
    this.#db.close();
  }
}

let shared: Promise<BrowserPeerStore> | undefined;

/** One shared store per origin between a Settings UI and a sync coordinator. */
export function getBrowserPeerStore(): Promise<BrowserPeerStore> {
  shared ??= BrowserPeerStore.open().catch((error: unknown) => {
    shared = undefined;
    throw error;
  });
  return shared;
}
