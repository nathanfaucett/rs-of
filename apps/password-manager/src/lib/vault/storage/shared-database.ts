import { type Client, Database, SqlError } from "@ofsdk/sql";
import { recordPristineVault } from "$lib/devices/vault-binding";
import { VAULT_DATABASE_NAME, VAULT_SCHEMA } from "./vault-format";

export const SHARED_DB_NAME = VAULT_DATABASE_NAME;

let provenance: Promise<void> | undefined;

function recordProvenance(database: Database) {
  provenance ??= (async () => {
    if ((await database.initialRestoreIsEligible()) && !(await database.initialRestoreTag())) {
      await recordPristineVault();
    }
  })().catch(() => {
    // Local use and Storage do not require direct-sync provenance.
    provenance = undefined;
  });
  return provenance;
}

export async function openSharedDatabase(): Promise<Database> {
  const database = await Database.open(SHARED_DB_NAME);
  try {
    try {
      await database.isSchemaInitialized(VAULT_SCHEMA);
    } catch (cause) {
      if (!(cause instanceof SqlError) || cause.kind !== "unsupported") throw cause;
      throw new Error(
        "Unsupported Password Manager vault format. Keep your data and backups. To start over, reset Password Manager site data or use a new browser profile. There is no migration.",
        { cause }
      );
    }
    await recordProvenance(database);
    return database;
  } catch (error) {
    database.close();
    throw error;
  }
}

export async function initializeVaultDatabase(database: Database): Promise<Client> {
  const client = database.client();
  try {
    await database.withSchemaTransaction(VAULT_SCHEMA, async () => {});
    return client;
  } catch (error) {
    client.close();
    throw error;
  }
}

export async function getSharedClient(): Promise<Client> {
  const database = await openSharedDatabase();
  try {
    return await initializeVaultDatabase(database);
  } finally {
    database.close();
  }
}
