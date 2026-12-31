import type { MigrationFiles } from "@ofsdk/sql";
import {
  localIdentityDatabaseNames,
  localVaultDatabaseNames,
} from "$lib/vault/storage/local-databases";
import { openVaultDatabase } from "$lib/vault/storage/shared-database";
import { vaultMigrations } from "$lib/vault/storage/vault-format";
import { listVaults, unlockVault } from "$lib/vault/vault";

async function deleteDatabase(name: string): Promise<void> {
  await new Promise<void>((resolve, reject) => {
    const request = indexedDB.deleteDatabase(name);
    request.onsuccess = () => resolve();
    request.onerror = () => reject(request.error);
    request.onblocked = () => reject(new Error(`${name} is still open`));
  });
}

export async function clearStorage(): Promise<void> {
  // Delete every vault database to free quota, and every local identity database so each test starts a clean device
  const vaultNames = await localVaultDatabaseNames();
  const identityNames = await localIdentityDatabaseNames();
  await Promise.all([
    ...[...vaultNames, ...identityNames].map((name) => deleteDatabase(`ofdb:sql:${name}`)),
    deleteDatabase("password-manager-lock-policy"),
    deleteDatabase("password-manager-shared-vaults"),
  ]);
}

export async function getStorageClient(databaseName: string): Promise<{
  client: import("@ofsdk/sql").Client;
  close: () => void;
}> {
  const database = await openVaultDatabase(databaseName);
  const client = database.client();
  database.close();
  await client.migrate(vaultMigrations);
  return {
    client,
    close() {
      client.close();
    },
  };
}

/** The same versions with different SQL text. */
export function changedMigrations(files: MigrationFiles): MigrationFiles {
  return Object.fromEntries(
    Object.entries(files).map(([path, sql]) => [path, `${sql}-- changed\n`])
  );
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
