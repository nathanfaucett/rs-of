import type { Client, Database } from "@ofsdk/sql";
import { openUserIdentity } from "../user-identity";
import {
  createEncryptedVault,
  unlockEncryptedVault,
  type VaultDatabase,
  type VaultHandle,
} from "./encrypted-vault";
import { deleteLocalVaultDatabase, localVaultDatabaseNames } from "./storage/local-databases";
import {
  forgetSharedVault,
  LOCAL_IDENTITY_SUBJECT,
  recordSharedVault,
} from "./storage/local-shared-vaults";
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
      identity.subject ?? LOCAL_IDENTITY_SUBJECT,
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

/** One shared vault, as the member's own identity opens it on this device. */
export type SharedVault = Readonly<{
  vaultId: string;
  name: string;
  createdAt: string;
  /** The protected key the owner wrapped to this User's public key. */
  protectedKey: string;
  /** The owner's Storage Resource, which carries the shared vault's rows and its grant. */
  resourceId: string;
  /** This User's own identity, which unwraps the protected key. */
  subject: string;
}>;

/**
 * Creates the local database for a vault another User shared, with the protected key this
 * User's identity unwraps. The vault keeps its own database, never the primary one, and it
 * records the Resource it synchronizes with, because the member has no creation key for it.
 */
export async function joinSharedVault(vault: SharedVault): Promise<VaultIdentity> {
  const databaseName = vaultDatabaseName(vault.vaultId);
  const database = await openVaultDatabase(databaseName);
  try {
    await database.withSchemaTransaction(VAULT_SCHEMA, async (transaction) => {
      await transaction.executeRaw(
        "INSERT INTO vaults (id, name, created_at, status) VALUES (?, ?, ?, 'ready')",
        dbParams(vault.vaultId, vault.name, vault.createdAt)
      );
      await transaction.executeRaw(
        "INSERT INTO protected_vault_keys (id, vault_id, ciphertext) VALUES (?, ?, ?)",
        dbParams(crypto.randomUUID(), vault.vaultId, vault.protectedKey)
      );
    });
  } finally {
    database.close();
  }
  await recordSharedVault(databaseName, { resourceId: vault.resourceId, subject: vault.subject });
  return {
    id: vault.vaultId,
    label: vault.name,
    status: "ready",
    databaseName,
    subject: vault.subject,
  };
}

/** Deletes only this vault's local database; other local vaults and remote Resources stay. */
export async function deleteVault(id: string): Promise<void> {
  const identities = await listVaults();
  const databaseName = identities.find((vault) => vault.id === id)?.databaseName;
  if (!databaseName) throw new Error(`Vault ${id} not found`);
  await forgetSharedVault(databaseName);
  await deleteLocalVaultDatabase(databaseName);
}

export type { VaultHandle, VaultIdentity };
