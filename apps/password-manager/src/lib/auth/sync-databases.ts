import {
  USER_IDENTITY_SCHEMA,
  userIdentityDatabaseName,
  userIdentityHistoryRecords,
} from "$lib/user-identity";
import {
  localIdentityDatabaseNames,
  localVaultDatabaseNames,
} from "$lib/vault/storage/local-databases";
import { LOCAL_IDENTITY_SUBJECT } from "$lib/vault/storage/local-shared-vaults";
import { openIdentityDatabase, openVaultDatabase } from "$lib/vault/storage/shared-database";
import {
  PRIMARY_VAULT_DATABASE_NAME,
  validateVaultDatabase,
  vaultHistoryRecords,
} from "$lib/vault/storage/vault-format";

export async function syncDatabaseNames(): Promise<string[]> {
  const identity = new Set(await localIdentityDatabaseNames());
  identity.add(await userIdentityDatabaseName(LOCAL_IDENTITY_SUBJECT));
  const vaults = await localVaultDatabaseNames();
  return [...identity, ...(vaults.length > 0 ? vaults : [PRIMARY_VAULT_DATABASE_NAME])];
}

export async function openSyncDatabase(name: string, ownedVault = false) {
  const identity = name.startsWith("password-manager-user-identity-");
  const database = await (identity ? openIdentityDatabase(name) : openVaultDatabase(name));
  return {
    database,
    records: identity ? userIdentityHistoryRecords : vaultHistoryRecords,
    validate: identity
      ? validateIdentityDatabase
      : ownedVault
        ? validateOwnedVault
        : validateVaultDatabase,
  };
}

async function validateIdentityDatabase(
  database: Awaited<ReturnType<typeof openIdentityDatabase>>
) {
  if (!(await database.isSchemaInitialized(USER_IDENTITY_SCHEMA))) {
    throw new Error("This database is not a Password Manager User identity.");
  }
}

export async function validateOwnedVault(database: Awaited<ReturnType<typeof openVaultDatabase>>) {
  await validateVaultDatabase(database);
  const client = database.client();
  try {
    const rows = await client.execute("SELECT id FROM vaults LIMIT 2", () => true);
    if (rows.length !== 1) throw new Error("An owned vault Resource must hold exactly one vault.");
  } finally {
    client.close();
  }
}
