import { type Client, Database } from "@ofsdk/sql";
import { MIGRATIONS } from "./schema";

export const SHARED_DB_NAME = "password-manager-v1";

export function openSharedDatabase(): Promise<Database> {
  return Database.open(SHARED_DB_NAME);
}

export async function getSharedClient(): Promise<Client> {
  return navigator.locks.request(`${SHARED_DB_NAME}:migrations`, async () => {
    const db = await openSharedDatabase();
    const client = db.client();
    try {
      await client.migrate(MIGRATIONS);
      return client;
    } catch (error) {
      client.close();
      throw error;
    } finally {
      db.close();
    }
  });
}
