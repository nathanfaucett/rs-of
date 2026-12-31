import { bytesToHex } from "@noble/hashes/utils.js";
import { type Client, Database } from "@ofsdk/sql";
import { openUserIdentity, type UserIdentity } from "../user-identity";
import {
  createEncryptedVault,
  resumeEncryptedVault,
  unlockEncryptedVault,
  type VaultDatabase,
  type VaultHandle,
} from "./encrypted-vault";
import { bindAccountVault, forgetAccountVault } from "./storage/account-vaults";
import { fromBase64 } from "./storage/crypto";
import { localVaultDatabaseNames } from "./storage/local-databases";
import {
  forgetSharedVault,
  LOCAL_IDENTITY_SUBJECT,
  recordSharedVault,
} from "./storage/local-shared-vaults";
import { openVaultDatabase, retryRead } from "./storage/shared-database";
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
  async function writeBatch(statements: { sql: string; params: string[] }[], guard?: () => void) {
    if (!schemaInitialized && initializeWithDatabase) {
      await initializeWithDatabase.withSchemaTransaction(VAULT_SCHEMA, async (transaction) => {
        for (const { sql, params } of statements) {
          await transaction.executeRaw(sql, dbParams(...params));
        }
        guard?.();
      });
      schemaInitialized = true;
      return;
    }
    const tx = await client.transaction();
    try {
      for (const { sql, params } of statements) await tx.executeRaw(sql, dbParams(...params));
      guard?.();
      await tx.commit();
    } catch (error) {
      await tx.rollback().catch(() => {});
      throw error;
    } finally {
      tx.close();
    }
  }

  return {
    read: (sql, parse, params) => client.execute(sql, parse, dbParams(...params)),
    write: (sql, params, guard) => writeBatch([{ sql, params }], guard),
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

export async function createVault(
  credential: string | UserIdentity,
  name: string,
  guard?: () => void,
  watchCommits = true
): Promise<VaultHandle> {
  const id = crypto.randomUUID();
  const subject =
    typeof credential === "string" ? LOCAL_IDENTITY_SUBJECT : credential.record.subject;
  const databaseName =
    subject !== LOCAL_IDENTITY_SUBJECT || (await primaryVaultTaken())
      ? vaultDatabaseName(id)
      : PRIMARY_VAULT_DATABASE_NAME;
  const database = await openVaultDatabase(databaseName);
  const client = database.client();
  const vaultDatabase = localDatabase(client, true, database);
  try {
    const identity =
      typeof credential === "string"
        ? await openUserIdentity(LOCAL_IDENTITY_SUBJECT, credential)
        : credential;
    guard?.();
    if (subject !== LOCAL_IDENTITY_SUBJECT) {
      await bindAccountVault(databaseName, { subject, remoteName: databaseName });
    }
    return await createEncryptedVault(
      vaultDatabase,
      name,
      id,
      identity.publicKey,
      databaseName,
      guard,
      subject,
      watchCommits
    );
  } catch (error) {
    await vaultDatabase.close();
    throw error;
  }
}

export async function unlockVault(
  credential: string | UserIdentity,
  identity: VaultIdentity,
  watchCommits = true
): Promise<VaultHandle> {
  return openExistingVault(identity, (database, subject) =>
    unlockEncryptedVault(
      database,
      credential,
      identity.id,
      subject,
      identity.databaseName,
      watchCommits
    )
  );
}

export function resumeVault(
  identity: VaultIdentity,
  key: string,
  watchCommits = true
): Promise<VaultHandle> {
  return openExistingVault(identity, async (database, subject) => {
    const bytes = new Uint8Array(fromBase64(key));
    try {
      return await resumeEncryptedVault(
        database,
        identity.id,
        subject,
        identity.databaseName,
        bytes,
        watchCommits
      );
    } catch (error) {
      bytes.fill(0);
      throw error;
    }
  });
}

async function openExistingVault(
  identity: VaultIdentity,
  open: (database: VaultDatabase, subject: string) => Promise<VaultHandle | null>
): Promise<VaultHandle> {
  const database = await openVaultDatabase(identity.databaseName);
  let client: Client | undefined;
  try {
    if (!(await database.isSchemaInitialized(VAULT_SCHEMA))) throw new Error("Vault not found");
    client = database.client();
    const vault = await open(
      localDatabase(client, true, undefined, database),
      identity.subject ?? LOCAL_IDENTITY_SUBJECT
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
      identities.push(...(await retryRead(() => readVaultIdentities(database, databaseName))));
    } finally {
      database.close();
    }
  }
  return identities;
}

async function readVaultIdentities(database: Database, databaseName: string) {
  if (!(await database.isSchemaInitialized(VAULT_SCHEMA))) return [];
  const client = database.client();
  try {
    return await createVaultRegistry(client).listVaultIdentities(databaseName);
  } finally {
    client.close();
  }
}

/** Bind before opening the database so even an interrupted join resumes by Resource ID. */
export async function joinSharedVault(vaultId: string, resourceId: string, subject: string) {
  const key = new TextEncoder().encode(JSON.stringify([subject, resourceId]));
  const id = bytesToHex(new Uint8Array(await crypto.subtle.digest("SHA-256", key)));
  const databaseName = vaultDatabaseName(id);
  await recordSharedVault(databaseName, { resourceId, subject, vaultId });
  const database = await openVaultDatabase(databaseName);
  database.close();
  return databaseName;
}

/** Deletes only this vault's local database; other local vaults and remote Resources stay. */
export async function deleteVault(id: string): Promise<void> {
  const identities = await listVaults();
  const databaseName = identities.find((vault) => vault.id === id)?.databaseName;
  if (!databaseName) throw new Error(`Vault ${id} not found`);
  await forgetSharedVault(databaseName);
  await Database.delete(databaseName);
  await forgetAccountVault(databaseName);
}

export type { VaultHandle, VaultIdentity };
