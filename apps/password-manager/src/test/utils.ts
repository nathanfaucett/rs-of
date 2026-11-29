import { getSharedClient, SHARED_DB_NAME } from "$lib/vault/storage/shared-database";

export async function clearStorage(): Promise<void> {
  // Delete the shared DB to free up quota
  await new Promise<void>((resolve, reject) => {
    const request = indexedDB.deleteDatabase(`ofdb:sql:${SHARED_DB_NAME}`);
    request.onsuccess = () => resolve();
    request.onerror = () => reject(request.error);
    request.onblocked = () => reject(new Error("Shared database still open"));
  });
}

export async function getStorageClient(): Promise<{
  client: import("@ofsdk/sql").Client;
  close: () => void;
}> {
  const client = await getSharedClient();
  return {
    client,
    close() {
      client.close();
    },
  };
}

export function secureNote(notes: string) {
  const date = new Date().toISOString();
  return JSON.stringify({
    id: crypto.randomUUID(),
    kind: "secureNote",
    name: notes,
    notes,
    createdAt: date,
    updatedAt: date,
  });
}
