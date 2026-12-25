/**
 * One shared vault this device joined. The binding is a device-local choice and it never
 * syncs: the shared vault synchronizes with its owner's Resource by Resource ID, because the
 * member has no creation key for it, and it opens with this User's own identity.
 */
const databaseName = "password-manager-shared-vaults";
const objectStore = "vault";

/** The identity a vault this User owns opens with, when no shared binding records another. */
export const LOCAL_IDENTITY_SUBJECT = "local";

export type SharedVaultBinding = Readonly<{
  /** The owner's Storage Resource, which carries the shared vault's rows and its grant. */
  resourceId: string;
  vaultId: string;
  /** This User's own identity, which unwraps the protected key for this vault. */
  subject: string;
}>;

function openDatabase(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(databaseName, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(objectStore);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function committed(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onabort = () => reject(tx.error);
  });
}

function parse(value: unknown): SharedVaultBinding | undefined {
  if (typeof value !== "object" || value === null) return undefined;
  const record = value as Record<string, unknown>;
  if (
    typeof record["resourceId"] !== "string" ||
    typeof record["subject"] !== "string" ||
    typeof record["vaultId"] !== "string"
  ) {
    return undefined;
  }
  return {
    resourceId: record["resourceId"],
    subject: record["subject"],
    vaultId: record["vaultId"],
  };
}

/** Records how one local database binds to a shared Resource. */
export async function recordSharedVault(
  databaseName: string,
  binding: SharedVaultBinding
): Promise<void> {
  const db = await openDatabase();
  try {
    const tx = db.transaction(objectStore, "readwrite");
    const done = committed(tx);
    const store = tx.objectStore(objectStore);
    const saved = store.get(databaseName);
    let conflict = false;
    saved.onsuccess = () => {
      const existing = parse(saved.result);
      conflict =
        existing !== undefined &&
        (existing.resourceId !== binding.resourceId ||
          existing.subject !== binding.subject ||
          existing.vaultId !== binding.vaultId);
      if (!existing) store.put(binding, databaseName);
    };
    await done;
    if (conflict) throw new Error("This vault is already bound to another Resource or User.");
  } finally {
    db.close();
  }
}

/** The binding for one local database, or nothing when this User owns its vault. */
export async function readSharedVaultBinding(
  databaseName: string
): Promise<SharedVaultBinding | undefined> {
  const db = await openDatabase();
  try {
    return parse(
      await new Promise((resolve, reject) => {
        const request = db.transaction(objectStore).objectStore(objectStore).get(databaseName);
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
      })
    );
  } finally {
    db.close();
  }
}

/** Forgets the binding, so a deleted vault leaves no local record. */
export async function forgetSharedVault(databaseName: string): Promise<void> {
  const db = await openDatabase();
  try {
    const tx = db.transaction(objectStore, "readwrite");
    const done = committed(tx);
    tx.objectStore(objectStore).delete(databaseName);
    await done;
  } finally {
    db.close();
  }
}
