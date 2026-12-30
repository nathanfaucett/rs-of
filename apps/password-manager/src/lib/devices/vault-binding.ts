import { getBrowserPeerStore, type PeerStoreSettings } from "@ofsdk/sdk";
import { isVaultDatabaseName, PRIMARY_VAULT_DATABASE_NAME } from "$lib/vault/storage/vault-format";

export function roomDatabase(
  bound: string | undefined,
  open: string | undefined,
  available: readonly { databaseName: string }[],
  extension: boolean
): string | undefined {
  if (bound || open) return bound ?? open;
  if (extension || !available.length) return PRIMARY_VAULT_DATABASE_NAME;
  return available.length === 1 ? available[0]?.databaseName : undefined;
}

/** One durable Room binding for a single local vault. Other vaults can still use Storage. */
export type VaultSyncMode = Readonly<{
  kind: "direct";
  roomId: string;
  databaseName: string;
  offerLocalIdentity?: true;
}>;

const databaseName = "password-manager-devices";
const objectStore = "local";
const rebinding = "Direct vault sync is already bound to another Room.";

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

function parseMode(value: unknown): VaultSyncMode | undefined {
  if (value === undefined) return undefined;
  if (typeof value === "object" && value !== null && "kind" in value) {
    if (
      value.kind === "direct" &&
      "roomId" in value &&
      typeof value.roomId === "string" &&
      /^[0-9a-f]{64}$/.test(value.roomId) &&
      "databaseName" in value &&
      typeof value.databaseName === "string" &&
      isVaultDatabaseName(value.databaseName)
    ) {
      return { kind: "direct", roomId: value.roomId, databaseName: value.databaseName };
    }
    throw new Error("Could not read vault sync mode.");
  }
  throw new Error("Could not read vault sync mode.");
}

export async function readVaultSyncMode(): Promise<VaultSyncMode | undefined> {
  const db = await openDatabase();
  return parseMode(
    await read(db.transaction(objectStore).objectStore(objectStore), "vaultSyncMode")
  );
}

export async function recordPristineVault(vaultDatabase: string): Promise<void> {
  const db = await openDatabase();
  const tx = db.transaction(objectStore, "readwrite");
  const done = committed(tx);
  tx.objectStore(objectStore).put(true, `vaultKnownPristine:${vaultDatabase}`);
  await done;
}

export async function claimVaultSyncMode(mode: VaultSyncMode): Promise<VaultSyncMode> {
  const db = await openDatabase();
  const { settings } = await getBrowserPeerStore();
  const tx = db.transaction(objectStore, "readwrite");
  const done = committed(tx);
  const store = tx.objectStore(objectStore);
  const saved = store.get("vaultSyncMode");
  const pristine = store.get(`vaultKnownPristine:${mode.databaseName}`);
  let selected: VaultSyncMode | undefined;
  let failure = "Select a Room and save the signaling URL first.";
  // The last issued request completes after the earlier ones in the same transaction.
  pristine.onsuccess = () => {
    try {
      selected = parseMode(saved.result);
    } catch {
      failure = "Could not read vault sync mode.";
      return;
    }
    if (selected) {
      if (selected.roomId !== mode.roomId || selected.databaseName !== mode.databaseName) {
        selected = undefined;
        failure = rebinding;
      }
      return;
    }
    if (pristine.result !== true) {
      failure =
        "This vault has unknown sync history. Back it up and import it in a new browser profile to use direct sync.";
      return;
    }
    if (settings.roomId !== mode.roomId || !settings.signalingUrl) return;
    selected = mode;
    store.put(mode, "vaultSyncMode");
  };
  await done;
  if (!selected) throw new Error(failure);
  return Object.freeze(selected);
}

/**
 * Releases the bound Room. Only an explicit new sync chain calls this, because the next
 * Room binds to this vault database and the old approved devices no longer do.
 */
export async function releaseVaultSyncMode(): Promise<void> {
  const db = await openDatabase();
  const tx = db.transaction(objectStore, "readwrite");
  const done = committed(tx);
  tx.objectStore(objectStore).delete("vaultSyncMode");
  await done;
}

/** Saves device settings. A Room that direct vault sync already uses cannot change. */
export async function saveDeviceSettings(settings: PeerStoreSettings): Promise<void> {
  const bound = await readVaultSyncMode();
  if (bound && bound.roomId !== settings.roomId) throw new Error(rebinding);
  await (await getBrowserPeerStore()).saveSettings(settings);
}
