export type SavedSyncSession = { node: string; entries: Record<string, string> };

// Content scripts have the page's IndexedDB, not the extension origin's IndexedDB.
async function withSessionStore<T>(
  mode: IDBTransactionMode,
  operation: (store: IDBObjectStore) => IDBRequest<T>
): Promise<T> {
  const database = await new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open("password-manager-sync-session", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("session");
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  try {
    return await new Promise<T>((resolve, reject) => {
      const transaction = database.transaction("session", mode);
      const request = operation(transaction.objectStore("session"));
      transaction.oncomplete = () => resolve(request.result);
      transaction.onabort = () => reject(transaction.error);
    });
  } finally {
    database.close();
  }
}

export function readSyncSession(): Promise<SavedSyncSession | undefined> {
  return withSessionStore("readonly", (store) => store.get("current"));
}

export async function saveSyncSession(session: SavedSyncSession | undefined): Promise<void> {
  if (session) await withSessionStore("readwrite", (store) => store.put(session, "current"));
  else await withSessionStore("readwrite", (store) => store.delete("current"));
}
