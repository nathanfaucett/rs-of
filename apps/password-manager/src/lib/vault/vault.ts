import type { Client, Database } from "@ofsdk/sql";
import { openUserIdentity } from "../user-identity";
import {
  createEncryptedVault,
  LOCAL_IDENTITY_SUBJECT,
  unlockEncryptedVault,
  type VaultDatabase,
  type VaultHandle,
} from "./encrypted-vault";
import { deleteLocalVaultDatabase, localVaultDatabaseNames } from "./storage/local-databases";
import { openVaultDatabase } from "./storage/shared-database";
import { createVaultRegistry, type VaultIdentity } from "./storage/VaultRegistry";
import {
  dbParams,
  PRIMARY_VAULT_DATABASE_NAME,
  parseText,
  parseVaultRow,
  sharedEncryptedRows,
  VAULT_SCHEMA,
  vaultDatabaseName,
} from "./storage/vault-format";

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
      return;
    }
    const tx = await client.transaction();
    try {
      for (const { sql, params } of statements) await tx.executeRaw(sql, dbParams(...params));
      await tx.commit();
    } catch (error) {
      await tx.rollback();
      throw error;
    }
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

/** The owner's first vault keeps the primary database name and its Storage creation key. */
async function primaryVaultTaken(): Promise<boolean> {
  const database = await openVaultDatabase(PRIMARY_VAULT_DATABASE_NAME);
  try {
    if (!(await database.isSchemaInitialized(VAULT_SCHEMA))) return false;
    const client = database.client();
    try {
      const rows = await client.execute(
        "SELECT id FROM vaults LIMIT 1",
        (row) => parseText(row, "id"),
        []
      );
      return rows.length > 0;
    } finally {
      client.close();
    }
  } finally {
    database.close();
  }
}

export async function createVault(password: string, name: string): Promise<VaultHandle> {
  const id = crypto.randomUUID();
  const databaseName = (await primaryVaultTaken())
    ? vaultDatabaseName(id)
    : PRIMARY_VAULT_DATABASE_NAME;
  const database = await openVaultDatabase(databaseName);
  const client = database.client();
  const vaultDatabase = localDatabase(client, true, database);
  const { publicKey } = await openUserIdentity(LOCAL_IDENTITY_SUBJECT, password);
  try {
    return await createEncryptedVault(vaultDatabase, name, id, publicKey, databaseName);
  } catch (error) {
    await vaultDatabase.close();
    throw error;
  }
}

export async function unlockVault(password: string, identity: VaultIdentity): Promise<VaultHandle> {
  const database = await openVaultDatabase(identity.databaseName);
  if (!(await database.isSchemaInitialized(VAULT_SCHEMA))) throw new Error("Vault not found");
  let client: Client | undefined;
  try {
    client = database.client();
    const vault = await unlockEncryptedVault(
      localDatabase(client, true, undefined, database),
      password,
      identity.id,
      LOCAL_IDENTITY_SUBJECT,
      identity.databaseName
    );
    if (!vault) throw new Error("Vault not found");
    return vault;
  } catch (error) {
    client?.close();
    database.close();
    throw error;
  }
}

/** Lists every local vault once, by its synced vault identity, across the local vault databases. */
export async function listVaults(): Promise<VaultIdentity[]> {
  const identities: VaultIdentity[] = [];
  for (const databaseName of await localVaultDatabaseNames()) {
    const database = await openVaultDatabase(databaseName);
    try {
      if (!(await database.isSchemaInitialized(VAULT_SCHEMA))) continue;
      const client = database.client();
      try {
        identities.push(...(await createVaultRegistry(client).listVaultIdentities(databaseName)));
      } finally {
        client.close();
      }
    } finally {
      database.close();
    }
  }
  return identities;
}

/** Deletes only this vault's local database; other local vaults and remote Resources stay. */
export async function deleteVault(id: string): Promise<void> {
  const identities = await listVaults();
  const databaseName = identities.find((vault) => vault.id === id)?.databaseName;
  if (!databaseName) throw new Error(`Vault ${id} not found`);
  await deleteLocalVaultDatabase(databaseName);
}

export type { VaultHandle, VaultIdentity };
