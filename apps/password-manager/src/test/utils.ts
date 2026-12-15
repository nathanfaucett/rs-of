import { userIdentityDatabaseName } from "$lib/user-identity";
import { LOCAL_IDENTITY_SUBJECT } from "$lib/vault/encrypted-vault";
import { getSharedClient, SHARED_DB_NAME } from "$lib/vault/storage/shared-database";

async function deleteDatabase(name: string): Promise<void> {
  await new Promise<void>((resolve, reject) => {
    const request = indexedDB.deleteDatabase(`ofdb:sql:${name}`);
    request.onsuccess = () => resolve();
    request.onerror = () => reject(request.error);
    request.onblocked = () => reject(new Error(`${name} is still open`));
  });
}

export async function clearStorage(): Promise<void> {
  // Delete the shared DB to free up quota, and the local identity DB so each test starts a clean device
  await Promise.all([
    deleteDatabase(SHARED_DB_NAME),
    deleteDatabase(await userIdentityDatabaseName(LOCAL_IDENTITY_SUBJECT)),
  ]);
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
