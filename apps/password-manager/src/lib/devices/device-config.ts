import { PeerApprovals, type PeerIdentity } from "@ofsdk/sdk";

export type DeviceSettings = Readonly<{ roomId: string; signalingUrl: string }>;

export type VaultSyncMode =
  | Readonly<{ kind: "storage" }>
  | Readonly<{ kind: "direct"; roomId: string }>;

function openDatabase(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open("password-manager-devices", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("local");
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
    db.transaction("local").objectStore("local"),
    "identity"
  );
  let pair = existing;
  if (!pair) {
    const newPair = await crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
    const tx = db.transaction("local", "readwrite");
    const done = committed(tx);
    const store = tx.objectStore("local");
    // Reread under the write lock so simultaneous first launches use the same key.
    const request = store.get("identity");
    request.onsuccess = () => {
      pair = (request.result as CryptoKeyPair | undefined) ?? newPair;
      if (!request.result) store.add(pair, "identity");
    };
    await done;
  }
  if (!pair || pair.privateKey.extractable) throw new Error("Invalid local device identity");
  const { privateKey, publicKey } = pair;
  const bytes = new Uint8Array(await crypto.subtle.exportKey("raw", publicKey));
  return Object.freeze({
    publicKey: Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join(""),
    async sign(message: Uint8Array<ArrayBuffer>) {
      return new Uint8Array(await crypto.subtle.sign("Ed25519", privateKey, message));
    },
  });
}

class DeviceConfig {
  readonly approvals: PeerApprovals;
  readonly identity: PeerIdentity;
  readonly #db: IDBDatabase;
  readonly #watchers = new Set<(settings: DeviceSettings) => void>();
  #settings: DeviceSettings;
  #vaultSyncMode?: VaultSyncMode;

  static async open() {
    const db = await openDatabase();
    try {
      const identity = await loadIdentity(db);
      const store = db.transaction("local").objectStore("local");
      const [keys, settings, mode] = await Promise.all([
        read<string[]>(store, "approvals"),
        read<DeviceSettings>(store, "settings"),
        read<VaultSyncMode>(store, "vaultSyncMode"),
      ]);
      return new DeviceConfig(
        db,
        identity,
        keys ?? [],
        settings ?? { roomId: "", signalingUrl: "" },
        mode
      );
    } catch (error) {
      db.close();
      throw error;
    }
  }

  private constructor(
    db: IDBDatabase,
    identity: PeerIdentity,
    keys: readonly string[],
    settings: DeviceSettings,
    mode?: VaultSyncMode
  ) {
    this.#db = db;
    this.identity = identity;
    this.#settings = Object.freeze(settings);
    this.#vaultSyncMode = mode && Object.freeze(mode);
    this.approvals = new PeerApprovals(identity.publicKey, keys, async (next) => {
      const added = next.filter((key) => !keys.includes(key));
      const removed = new Set(keys.filter((key) => !next.includes(key)));
      const tx = db.transaction("local", "readwrite");
      const done = committed(tx);
      const store = tx.objectStore("local");
      const request = store.get("approvals");
      request.onsuccess = () => {
        const saved = (request.result as string[] | undefined) ?? [];
        store.put(
          [...new Set([...saved.filter((key) => !removed.has(key)), ...added])],
          "approvals"
        );
      };
      await done;
      keys = next;
    });
  }

  get settings(): DeviceSettings {
    return this.#settings;
  }

  watchSettings(listener: (settings: DeviceSettings) => void): () => void {
    this.#watchers.add(listener);
    listener(this.#settings);
    return () => this.#watchers.delete(listener);
  }

  get vaultSyncMode(): VaultSyncMode | undefined {
    return this.#vaultSyncMode;
  }

  async claimVaultSyncMode(mode: VaultSyncMode): Promise<VaultSyncMode> {
    const tx = this.#db.transaction("local", "readwrite");
    const done = committed(tx);
    const store = tx.objectStore("local");
    const saved = store.get("vaultSyncMode");
    const settings = store.get("settings");
    let selected: VaultSyncMode | undefined;
    settings.onsuccess = () => {
      selected = saved.result as VaultSyncMode | undefined;
      const current = settings.result as DeviceSettings | undefined;
      if (
        !selected &&
        (mode.kind === "storage" || (current?.roomId === mode.roomId && current.signalingUrl))
      ) {
        selected = mode;
        store.add(mode, "vaultSyncMode");
      }
    };
    await done;
    if (!selected) throw new Error("Select a Room and save the signaling URL first.");
    this.#vaultSyncMode = Object.freeze(selected);
    return this.#vaultSyncMode;
  }

  async saveSettings(settings: DeviceSettings): Promise<void> {
    const next = Object.freeze({ ...settings });
    const tx = this.#db.transaction("local", "readwrite");
    const done = committed(tx);
    const store = tx.objectStore("local");
    const mode = store.get("vaultSyncMode");
    let blocked = false;
    mode.onsuccess = () => {
      const saved = mode.result as VaultSyncMode | undefined;
      blocked = saved?.kind === "direct" && saved.roomId !== next.roomId;
      if (!blocked) store.put(next, "settings");
    };
    await done;
    if (blocked) throw new Error("Direct vault sync is already bound to another Room.");
    this.#settings = next;
    for (const listener of this.#watchers) listener(next);
  }

  label(key: string): string {
    return localStorage.getItem(`pm:device-label:${key}`) ?? "";
  }

  setLabel(key: string, label: string): void {
    const name = `pm:device-label:${key}`;
    if (label.trim()) localStorage.setItem(name, label.trim());
    else localStorage.removeItem(name);
  }
}

let config: Promise<DeviceConfig> | undefined;

/** Shares the identity, ACL and selected Room between Settings and the app coordinator. */
export function getDeviceConfig(): Promise<DeviceConfig> {
  config ??= DeviceConfig.open().catch((error) => {
    config = undefined;
    throw error;
  });
  return config;
}
