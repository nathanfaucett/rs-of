import {
  openIdentityDatabase,
  userIdentityDatabaseName,
  userIdentityHistoryRecords,
  userIdentityMigrations,
  validateIdentityStage,
} from "$lib/user-identity";
import { accountVault } from "$lib/vault/storage/account-vaults";
import {
  isIdentityDatabaseName,
  localVaultDatabaseNames,
} from "$lib/vault/storage/local-databases";
import {
  LOCAL_IDENTITY_SUBJECT,
  readSharedVaultBinding,
} from "$lib/vault/storage/local-shared-vaults";
import { autofillVault, invalidateMergedAutofill } from "$lib/vault/storage/mobile";
import { openVaultDatabase } from "$lib/vault/storage/shared-database";
import {
  migrateDatabase,
  PRIMARY_VAULT_DATABASE_NAME,
  parseText,
  validateVaultDatabase,
  vaultHistoryRecords,
  vaultMigrations,
} from "$lib/vault/storage/vault-format";

export async function syncDatabaseNames(): Promise<string[]> {
  const names = await localVaultDatabaseNames();
  const vaults = [];
  for (const name of names) {
    if (!(await accountVault(name)) && !(await readSharedVaultBinding(name))) vaults.push(name);
  }
  if (!names.length) vaults.push(PRIMARY_VAULT_DATABASE_NAME);
  return [await userIdentityDatabaseName(LOCAL_IDENTITY_SUBJECT), ...vaults];
}

export async function openSyncDatabase(name: string) {
  if (isIdentityDatabaseName(name)) {
    const database = await openIdentityDatabase(name);
    return {
      database,
      records: userIdentityHistoryRecords,
      migrate: (remote: typeof database) => migrateDatabase(remote, userIdentityMigrations),
      validate: (stage: typeof database) => validateIdentityDatabase(database, stage),
    };
  }
  const binding = await readSharedVaultBinding(name);
  const database = await openVaultDatabase(name);
  try {
    let expected = binding?.vaultId ?? (await readVaultId(database));
    return {
      database,
      records: vaultHistoryRecords,
      migrate: (remote: typeof database) => migrateDatabase(remote, vaultMigrations),
      async validate(stage: typeof database) {
        await validateVaultDatabase(stage);
        const id = await readVaultId(stage);
        expected ??= await readVaultId(database);
        if (!id || (expected && id !== expected)) {
          throw new Error("The replica must contain exactly the bound vault.");
        }
        if (autofillVault() === name) {
          await invalidateMergedAutofill(database, stage, vaultHistoryRecords);
        }
      },
    };
  } catch (error) {
    database.close();
    throw error;
  }
}

async function validateIdentityDatabase(
  database: Awaited<ReturnType<typeof openIdentityDatabase>>,
  stage: Awaited<ReturnType<typeof openIdentityDatabase>>
) {
  await validateIdentityStage(stage);
  if (!(await database.initialRestoreIsEligible())) {
    await invalidateMergedAutofill(database, stage, userIdentityHistoryRecords);
  }
}

async function readVaultId(database: Awaited<ReturnType<typeof openVaultDatabase>>) {
  if (await database.initialRestoreIsEligible()) return;
  const client = database.client();
  try {
    const rows = await client.execute("SELECT id FROM vaults LIMIT 2", (row) =>
      parseText(row, "id")
    );
    if (rows.length > 1) throw new Error("A replica must contain exactly one vault.");
    return rows[0];
  } finally {
    client.close();
  }
}
