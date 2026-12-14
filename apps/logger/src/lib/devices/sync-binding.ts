import { getBrowserPeerStore, type PeerStoreSettings } from "@ofsdk/sdk";

/**
 * One durable sync scope for this Logger installation. Direct device sync runs only in the
 * bound Room, and server sync runs only while no Room is bound to the installation. A
 * Logger installation that already uses signed-in Storage can bind to a Room; the Room
 * claim is durable and never changes after that.
 */
export type LoggerSyncMode = Readonly<{ kind: "direct"; roomId: string }>;

const databaseName = "logger-devices";
const objectStore = "local";
const rebinding = "Direct device sync is already bound to another Room.";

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

/** Records from before direct sync, including the removed `storage` mode, hold no Room. */
function parseMode(value: unknown): LoggerSyncMode | undefined {
  if (value === undefined || value === null) return undefined;
  if (typeof value === "object" && "kind" in value) {
    if (
      value.kind === "direct" &&
      "roomId" in value &&
      typeof value.roomId === "string" &&
      /^[0-9a-f]{64}$/.test(value.roomId)
    ) {
      return { kind: "direct", roomId: value.roomId };
    }
    if (value.kind === "storage") return undefined;
    throw new Error("Could not read Logger sync mode.");
  }
  throw new Error("Could not read Logger sync mode.");
}

export async function readLoggerSyncMode(): Promise<LoggerSyncMode | undefined> {
  const db = await openDatabase();
  return parseMode(
    await read(db.transaction(objectStore).objectStore(objectStore), "loggerSyncMode")
  );
}

export async function claimLoggerSyncMode(mode: LoggerSyncMode): Promise<LoggerSyncMode> {
  const db = await openDatabase();
  const { settings } = await getBrowserPeerStore();
  const tx = db.transaction(objectStore, "readwrite");
  const done = committed(tx);
  const store = tx.objectStore(objectStore);
  const saved = store.get("loggerSyncMode");
  let selected: LoggerSyncMode | undefined;
  let failure = "Select a Room and save the signaling URL first.";
  // The last issued request completes after the earlier ones in the same transaction.
  saved.onsuccess = () => {
    try {
      selected = parseMode(saved.result);
    } catch {
      failure = "Could not read Logger sync mode.";
      return;
    }
    if (selected) {
      if (selected.roomId !== mode.roomId) failure = rebinding;
      return;
    }
    if (settings.roomId !== mode.roomId || !settings.signalingUrl) return;
    selected = mode;
    store.put(mode, "loggerSyncMode");
  };
  await done;
  if (!selected) throw new Error(failure);
  return Object.freeze(selected);
}

/**
 * Releases the bound Room. Only an explicit new sync chain calls this, because the
 * next Room binds to this installation data and the old approved devices no longer do.
 */
export async function releaseLoggerSyncMode(): Promise<void> {
  const db = await openDatabase();
  const tx = db.transaction(objectStore, "readwrite");
  const done = committed(tx);
  tx.objectStore(objectStore).delete("loggerSyncMode");
  await done;
}

/** Saves device settings. A Room that direct Logger sync already uses cannot change. */
export async function saveDeviceSettings(settings: PeerStoreSettings): Promise<void> {
  const bound = await readLoggerSyncMode();
  if (bound?.kind === "direct" && bound.roomId !== settings.roomId) throw new Error(rebinding);
  await (await getBrowserPeerStore()).saveSettings(settings);
}
