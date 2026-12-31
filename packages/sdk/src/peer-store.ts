import { parseSignalingUrl } from "@ofsdk/signaling-client";
import { appName } from "./app-names.js";
import { hex, isPeerKey, type PeerIdentity } from "./peer-identity.js";

export type AppJson = string | number | boolean | null | AppJson[] | { [key: string]: AppJson };

/** The one Room this app's data synchronizes in on this device. */
export type PeerRoom = Readonly<{
  id: string;
  phrase: string;
  /** Invitation key used only until the first group restore. */
  inviter?: string;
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
      (room.inviter !== undefined && !isPeerKey(room.inviter)) ||
      ![room.phrase, room.revision].every((text) => typeof text === "string" && text !== "")
    )
      throw new Error("Invalid Room");
    parseSignalingUrl(room.signalingUrl);
    return Object.freeze({ signalingUrl, room: Object.freeze({ ...room }) });
  } catch (cause) {
    throw new Error("Could not read device settings", { cause });
  }
}

/** Device identity and local Room settings. Membership lives in the Room's SQL database. */
export class BrowserPeerStore {
  readonly identity: PeerIdentity;
  readonly #db: IDBDatabase;
  #settings: PeerStoreSettings;

  private constructor(db: IDBDatabase, identity: PeerIdentity, settings: PeerStoreSettings) {
    this.#db = db;
    this.identity = identity;
    this.#settings = settings;
  }

  static async open(appId: string): Promise<BrowserPeerStore> {
    const db = await openDatabase(appName(appId, "peer"));
    try {
      const identity = await loadIdentity(db);
      const saved = db.transaction(objectStore).objectStore(objectStore);
      return new BrowserPeerStore(db, identity, parseSettings(await read(saved, "settings")));
    } catch (error) {
      db.close();
      throw error;
    }
  }

  get settings(): PeerStoreSettings {
    return this.#settings;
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
