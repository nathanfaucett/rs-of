import { type Client, Database, SqlError } from "@ofsdk/sql";
import { recordPristineVault } from "$lib/devices/vault-binding";
import { PRIMARY_VAULT_DATABASE_NAME, VAULT_SCHEMA } from "./vault-format";

const RESET_MESSAGE =
  "Unsupported Password Manager vault format. Keep your data and backups. To start over, reset Password Manager site data or use a new browser profile. There is no migration.";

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

export async function openVaultDatabase(name: string): Promise<Database> {
  const database = await Database.open(name);
  try {
    try {
      await database.isSchemaInitialized(VAULT_SCHEMA);
    } catch (cause) {
      if (!(cause instanceof SqlError) || cause.kind !== "unsupported") throw cause;
      throw new Error(RESET_MESSAGE, { cause });
    }
    await recordProvenance(database);
    return database;
  } catch (error) {
    database.close();
    throw error;
  }
}

export function openPrimaryVaultDatabase(): Promise<Database> {
  return openVaultDatabase(PRIMARY_VAULT_DATABASE_NAME);
}

/**
 * Opens the local User identity database, which carries its own schema.
 * The attachment validates that schema; opening must not reject it.
 */
export function openIdentityDatabase(name: string): Promise<Database> {
  return Database.open(name);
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

export async function getVaultDatabaseClient(name: string): Promise<Client> {
  const database = await openVaultDatabase(name);
  try {
    return await initializeVaultDatabase(database);
  } finally {
    database.close();
  }
}
