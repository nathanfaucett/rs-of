import { userIdentityDatabaseName } from "$lib/user-identity";
import { LOCAL_IDENTITY_SUBJECT } from "$lib/vault/encrypted-vault";
import { localVaultDatabaseNames } from "$lib/vault/storage/local-databases";
import { getVaultDatabaseClient } from "$lib/vault/storage/shared-database";
import { listVaults, unlockVault } from "$lib/vault/vault";

async function deleteDatabase(name: string): Promise<void> {
  await new Promise<void>((resolve, reject) => {
    const request = indexedDB.deleteDatabase(`ofdb:sql:${name}`);
    request.onsuccess = () => resolve();
    request.onerror = () => reject(request.error);
    request.onblocked = () => reject(new Error(`${name} is still open`));
  });
}

export async function clearStorage(): Promise<void> {
  // Delete every vault database to free quota, and the local identity DB so each test starts a clean device
  const vaultNames = await localVaultDatabaseNames();
  await Promise.all([
    ...vaultNames.map(deleteDatabase),
    deleteDatabase(await userIdentityDatabaseName(LOCAL_IDENTITY_SUBJECT)),
  ]);
}

export async function getStorageClient(databaseName: string): Promise<{
  client: import("@ofsdk/sql").Client;
  close: () => void;
}> {
  const client = await getVaultDatabaseClient(databaseName);
  return {
    client,
    close() {
      client.close();
    },
  };
}

/** Reopen a local vault the way the vault selector does, from its listed identity. */
export async function unlockVaultById(password: string, id: string) {
  const identity = (await listVaults()).find((vault) => vault.id === id);
  if (!identity) throw new Error(`Vault ${id} not found`);
  return unlockVault(password, identity);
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
