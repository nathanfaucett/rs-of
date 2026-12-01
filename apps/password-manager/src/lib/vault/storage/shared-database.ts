import { type Client, Database } from "@ofsdk/sql";
import { VAULT_SCHEMA } from "./schema";
import { validateVaultSchema } from "./validate-vault-database";

export const SHARED_DB_NAME = "password-manager-v1";

export function openSharedDatabase(): Promise<Database> {
  return Database.open(SHARED_DB_NAME);
}

export async function initializeVaultDatabase(database: Database): Promise<Client> {
  const client = database.client();
  try {
    if (await database.initialRestoreIsEligible()) {
      const transaction = await client.transaction();
      try {
        await transaction.executeRaw(VAULT_SCHEMA);
        await transaction.commit();
      } finally {
        transaction.close();
      }
    } else {
      await validateVaultSchema(database);
    }
    return client;
  } catch (error) {
    client.close();
    throw error;
  }
}

export async function getSharedClient(): Promise<Client> {
  return navigator.locks.request(`${SHARED_DB_NAME}:schema`, async () => {
    const database = await openSharedDatabase();
    try {
      return await initializeVaultDatabase(database);
    } finally {
      database.close();
    }
  });
}
