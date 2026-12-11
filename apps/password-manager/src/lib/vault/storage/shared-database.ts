import { type Client, Database } from "@ofsdk/sql";
import {
  VAULT_DATABASE_NAME,
  VAULT_SCHEMA,
  validateVaultAccountKeyEnvelopes,
} from "./vault-format";

export const SHARED_DB_NAME = VAULT_DATABASE_NAME;

// Only app writes signal here. Incoming history still notifies the SQL commit watchers.
export const localVaultCommits = new EventTarget();

export function notifyLocalVaultCommit() {
  localVaultCommits.dispatchEvent(new Event("commit"));
}

export async function openSharedDatabase(): Promise<Database> {
  const database = await Database.open(SHARED_DB_NAME);
  try {
    await database.bindSyncScope("");
    if (await database.matchesSchema(VAULT_SCHEMA)) {
      await validateVaultAccountKeyEnvelopes(database);
    }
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
