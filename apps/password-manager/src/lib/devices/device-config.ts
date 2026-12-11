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

let metadata: Promise<IDBDatabase> | undefined;

function database() {
  metadata ??= openDatabase().catch((error) => {
    metadata = undefined;
    throw error;
  });
  return metadata;
}

function parseMode(value: unknown): VaultSyncMode | undefined {
  if (value === undefined) return undefined;
  if (typeof value === "object" && value !== null && "kind" in value) {
    if (value.kind === "storage") return { kind: "storage" };
    if (
      value.kind === "direct" &&
      "roomId" in value &&
      typeof value.roomId === "string" &&
      /^[0-9a-f]{64}$/.test(value.roomId)
    ) {
      return { kind: "direct", roomId: value.roomId };
    }
  }
  throw new Error("Could not read vault sync mode.");
}

export async function readVaultSyncMode(): Promise<VaultSyncMode | undefined> {
  const db = await database();
  return parseMode(await read(db.transaction("local").objectStore("local"), "vaultSyncMode"));
}

export async function recordPristineVault(): Promise<void> {
  const db = await database();
  const tx = db.transaction("local", "readwrite");
  const done = committed(tx);
  tx.objectStore("local").put(true, "vaultKnownPristine");
  await done;
}

export async function claimVaultSyncMode(mode: VaultSyncMode): Promise<VaultSyncMode> {
  const db = await database();
  const tx = db.transaction("local", "readwrite");
  const done = committed(tx);
  const store = tx.objectStore("local");
  const saved = store.get("vaultSyncMode");
  const pristine = store.get("vaultKnownPristine");
  const settings = store.get("settings");
  let selected: VaultSyncMode | undefined;
  let failure = "Select a Room and save the signaling URL first.";
  settings.onsuccess = () => {
    try {
      selected = parseMode(saved.result);
    } catch {
      failure = "Could not read vault sync mode.";
      return;
    }
    if (selected) return;
    const current = settings.result as DeviceSettings | undefined;
    if (mode.kind === "direct") {
      if (pristine.result !== true) {
        failure =
          "This vault has unknown sync history. Back it up and import it in a new browser profile to use direct sync.";
        return;
      }
      if (current?.roomId !== mode.roomId || !current.signalingUrl) return;
    }
    selected = mode;
    store.add(mode, "vaultSyncMode");
  };
  await done;
  if (!selected) throw new Error(failure);
  return Object.freeze(selected);
}

class DeviceConfig {
  readonly approvals: PeerApprovals;
  readonly identity: PeerIdentity;
  readonly #db: IDBDatabase;
  readonly #revocations: BroadcastChannel;
  readonly #watchers = new Set<(settings: DeviceSettings) => void>();
  #settings: DeviceSettings;

  static async open() {
    const db = await database();
    const revocations = new BroadcastChannel("password-manager-device-revocations");
    const pending = new Set<string>();
    let config: DeviceConfig | undefined;
    revocations.onmessage = ({ data }) => {
      if (typeof data !== "string" || !/^[0-9a-f]{64}$/.test(data)) return;
      if (!config) pending.add(data);
      else if (data !== config.identity.publicKey) config.approvals.invalidate(data);
    };
    try {
      const identity = await loadIdentity(db);
      const store = db.transaction("local").objectStore("local");
      const [keys, settings] = await Promise.all([
        read<string[]>(store, "approvals"),
        read<DeviceSettings>(store, "settings"),
      ]);
      config = new DeviceConfig(
        db,
        identity,
        keys ?? [],
        settings ?? { roomId: "", signalingUrl: "" },
        revocations
      );
      for (const key of pending) {
        if (key !== identity.publicKey) config.approvals.invalidate(key);
      }
      pending.clear();
      return config;
    } catch (error) {
      revocations.close();
      throw error;
    }
  }

  private constructor(
    db: IDBDatabase,
    identity: PeerIdentity,
    keys: readonly string[],
    settings: DeviceSettings,
    revocations: BroadcastChannel
  ) {
    this.#db = db;
    this.#revocations = revocations;
    this.identity = identity;
    this.#settings = Object.freeze(settings);
    this.approvals = new PeerApprovals(identity.publicKey, keys, async (_, { key, approved }) => {
      const tx = db.transaction("local", "readwrite");
      const done = committed(tx);
      const store = tx.objectStore("local");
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

  async removeDevice(key: string): Promise<void> {
    const removed = this.approvals.remove(key);
    // Live tabs must stop using the key even if the write fails.
    this.#revocations.postMessage(key);
    await removed;
  }

  get settings(): DeviceSettings {
    return this.#settings;
  }

  watchSettings(listener: (settings: DeviceSettings) => void): () => void {
    this.#watchers.add(listener);
    listener(this.#settings);
    return () => this.#watchers.delete(listener);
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
