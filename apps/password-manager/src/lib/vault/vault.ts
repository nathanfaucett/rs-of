import type { Client, Database } from "@ofsdk/sql";
import {
  createEncryptedVault,
  unlockEncryptedVault,
  type VaultDatabase,
  type VaultHandle,
} from "./encrypted-vault";
import {
  notifyLocalVaultCommit,
  openSharedDatabase,
  SHARED_DB_NAME,
} from "./storage/shared-database";
import { createVaultRegistry, type VaultIdentity } from "./storage/VaultRegistry";
import { dbParams, parseVaultRow, sharedEncryptedRows, VAULT_SCHEMA } from "./storage/vault-format";

export function localDatabase(
  client: Client,
  ownsClient = false,
  initializeWithDatabase?: Database,
  commitSource?: Database
): VaultDatabase {
  let schemaInitialized = initializeWithDatabase === undefined;
  const commitDatabase = commitSource ?? initializeWithDatabase;
  async function writeBatch(statements: { sql: string; params: string[] }[]) {
    if (!schemaInitialized && initializeWithDatabase) {
      await initializeWithDatabase.withSchemaTransaction(VAULT_SCHEMA, async (transaction) => {
        for (const { sql, params } of statements) {
          await transaction.executeRaw(sql, dbParams(...params));
        }
      });
      schemaInitialized = true;
    } else {
      const tx = await client.transaction();
      try {
        for (const { sql, params } of statements) await tx.executeRaw(sql, dbParams(...params));
        await tx.commit();
      } catch (error) {
        await tx.rollback();
        throw error;
      }
    }
    if (commitDatabase?.storageName === SHARED_DB_NAME) notifyLocalVaultCommit();
  }

  return {
    read: (sql, parse, params) => client.execute(sql, parse, dbParams(...params)),
    write: (sql, params) => writeBatch([{ sql, params }]),
    writeBatch,
    parseMeta: parseVaultRow,
    encryptedRows: sharedEncryptedRows,
    ...(commitDatabase
      ? { onCommit: (listener: () => void) => commitDatabase.onCommit(listener) }
      : {}),
    async verifyExists(id) {
      await createVaultRegistry(client).findVault(id);
    },
    async close() {
      if (ownsClient) client.close();
      commitDatabase?.close();
    },
  };
}

export async function createVault(password: string, name: string): Promise<VaultHandle> {
  const database = await openSharedDatabase();
  const client = database.client();
  const vaultDatabase = localDatabase(client, true, database);
  try {
    return await createEncryptedVault(vaultDatabase, password, name);
  } catch (error) {
    await vaultDatabase.close();
    throw error;
  }
}

export async function unlockVault(password: string, id: string): Promise<VaultHandle> {
  const database = await openSharedDatabase();
  let client: Client | undefined;
  try {
    if (!(await database.isSchemaInitialized(VAULT_SCHEMA))) throw new Error("Vault not found");
    client = database.client();
    const vault = await unlockEncryptedVault(
      localDatabase(client, true, undefined, database),
      password,
      id
    );
    if (!vault) throw new Error("Vault not found");
    return vault;
  } catch (error) {
    client?.close();
    database.close();
    throw error;
  }
}

export async function listVaults(): Promise<VaultIdentity[]> {
  const database = await openSharedDatabase();
  try {
    if (!(await database.isSchemaInitialized(VAULT_SCHEMA))) return [];
    const client = database.client();
    try {
      return await createVaultRegistry(client).listVaultIdentities();
    } finally {
      client.close();
    }
  } finally {
    database.close();
  }
}

export type { VaultHandle, VaultIdentity };
