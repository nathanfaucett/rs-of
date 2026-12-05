import { type Client, Database } from "@ofsdk/sql";
import { VAULT_DATABASE_NAME, VAULT_SCHEMA } from "./vault-format";

export const SHARED_DB_NAME = VAULT_DATABASE_NAME;

export function openSharedDatabase(): Promise<Database> {
  return Database.open(SHARED_DB_NAME);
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
