import { Database } from "@ofsdk/sql";
import { app } from "$lib/app";
import {
  localIdentityDatabaseNames,
  localVaultDatabaseNames,
} from "$lib/vault/storage/local-databases";
import { getVaultDatabaseClient } from "$lib/vault/storage/shared-database";
import { listVaults, unlockVault } from "$lib/vault/vault";

/** Starts each test on a clean device, without any vault, identity, or local setting. */
export async function clearStorage(): Promise<void> {
  const vaultNames = await localVaultDatabaseNames();
  const identityNames = await localIdentityDatabaseNames();
  await Promise.all([...vaultNames, ...identityNames].map((name) => Database.delete(name)));
  await app.local.update(async (settings) => {
    for (const { key } of await settings.scanPrefix("")) await settings.delete(key);
  });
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
