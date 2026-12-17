import {
  deriveRoomId,
  getBrowserPeerStore,
  normalizeRoomPhrase,
  type PeerStoreSettings,
} from "@ofsdk/sdk";

/**
 * One durable sync scope for this Logger installation. Direct device sync runs only in the
 * bound Room, and server sync runs only while no Room is bound to the installation. A
 * Logger installation that already uses signed-in Storage can bind to a Room; the Room
 * claim is durable until an explicit restart.
 */
export type LoggerSyncMode = Readonly<{
  kind: "direct";
  roomId: string;
  phrase?: string;
  revision?: string;
}>;

const databaseName = "logger-devices";
const objectStore = "local";
export const loggerRoomLock = "logger-room";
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
    tx.onabort = () => reject(tx.error ?? new Error("Logger sync binding transaction aborted."));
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
      if (!("phrase" in value) && !("revision" in value)) {
        return { kind: "direct", roomId: value.roomId };
      }
      if (
        "phrase" in value &&
        typeof value.phrase === "string" &&
        "revision" in value &&
        typeof value.revision === "string" &&
        value.revision.length > 0
      ) {
        return {
          kind: "direct",
          roomId: value.roomId,
          phrase: value.phrase,
          revision: value.revision,
        };
      }
      throw new Error("Could not read Logger sync mode.");
    }
    if (value.kind === "storage") return undefined;
    throw new Error("Could not read Logger sync mode.");
  }
  throw new Error("Could not read Logger sync mode.");
}

export async function readLoggerSyncMode(): Promise<LoggerSyncMode | undefined> {
  const db = await openDatabase();
  try {
    return parseMode(
      await read(db.transaction(objectStore).objectStore(objectStore), "loggerSyncMode")
    );
  } finally {
    db.close();
  }
}

async function roomBinding(code: string) {
  const phrase = normalizeRoomPhrase(code);
  return Object.freeze({
    kind: "direct" as const,
    roomId: await deriveRoomId(phrase),
    phrase,
    revision: crypto.randomUUID(),
  });
}

export async function claimLoggerSyncMode(roomId: string, code: string): Promise<LoggerSyncMode> {
  const mode = await roomBinding(code);
  if (mode.roomId !== roomId) throw new Error("The sync code does not match the selected Room.");
  const settings = await (await getBrowserPeerStore()).reloadSettings();
  const db = await openDatabase();
  const tx = db.transaction(objectStore, "readwrite", { durability: "strict" });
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
  try {
    await done;
    if (!selected || selected.roomId !== mode.roomId) throw new Error(failure);
    return Object.freeze(selected);
  } finally {
    db.close();
  }
}

/** Atomically replaces the expected binding and retains the new Room code. */
export async function restartLoggerSyncMode(
  expected: LoggerSyncMode,
  code: string
): Promise<LoggerSyncMode> {
  const next = await roomBinding(code);
  const db = await openDatabase();
  try {
    const tx = db.transaction(objectStore, "readwrite", { durability: "strict" });
    const done = committed(tx);
    const store = tx.objectStore(objectStore);
    const saved = store.get("loggerSyncMode");
    let matched = false;
    let invalid = false;
    saved.onsuccess = () => {
      let current: LoggerSyncMode | undefined;
      try {
        current = parseMode(saved.result);
      } catch {
        invalid = true;
        return;
      }
      if (
        current?.roomId !== expected.roomId ||
        current.phrase !== expected.phrase ||
        current.revision !== expected.revision
      )
        return;
      matched = true;
      store.put(next, "loggerSyncMode");
    };
    await done;
    if (invalid) throw new Error("Could not read Logger sync mode.");
    if (!matched) throw new Error("Logger Room binding changed. Reload and try again.");
    return next;
  } finally {
    db.close();
  }
}

/** Removes the Room binding, so this profile can claim a Room again. */
export async function clearLoggerSyncMode(): Promise<void> {
  const db = await openDatabase();
  try {
    const tx = db.transaction(objectStore, "readwrite", { durability: "strict" });
    const done = committed(tx);
    tx.objectStore(objectStore).delete("loggerSyncMode");
    await done;
  } finally {
    db.close();
  }
}

/** Saves device settings. A Room that direct Logger sync already uses cannot change. */
export async function saveDeviceSettings(settings: PeerStoreSettings): Promise<void> {
  const bound = await readLoggerSyncMode();
  if (bound?.kind === "direct" && bound.roomId !== settings.roomId) throw new Error(rebinding);
  await (await getBrowserPeerStore()).saveSettings(settings);
}
