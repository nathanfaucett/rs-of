import type { Database } from "@ofsdk/sql";
import { recordPristineVault } from "$lib/devices/vault-binding";
import { openMigratedDatabase, vaultMigrations } from "./vault-format";

async function recordProvenance(database: Database, name: string) {
  if ((await database.initialRestoreIsEligible()) && !(await database.initialRestoreTag())) {
    await recordPristineVault(name);
  }
}

export async function openVaultDatabase(name: string): Promise<Database> {
  const database = await openMigratedDatabase(name, vaultMigrations);
  await recordProvenance(database, name).catch(() => {
    // Local use and Storage do not require direct-sync provenance.
  });
  return database;
}
