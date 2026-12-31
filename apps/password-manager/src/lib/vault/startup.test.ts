// @vitest-environment playwright
import { Database, MigrationError } from "@ofsdk/sql";
import { afterEach, expect, it } from "vitest";
import { changedMigrations, clearStorage } from "../../test/utils";
import { openVaultDatabase } from "./storage/shared-database";
import {
  openMigratedDatabase,
  PRIMARY_VAULT_DATABASE_NAME,
  vaultMigrations,
} from "./storage/vault-format";
import { createVault, listVaults, unlockVault } from "./vault";

afterEach(async () => {
  await clearStorage();
});

it("lists an empty store repeatedly without retaining SQL history", async () => {
  const database = await openVaultDatabase(PRIMARY_VAULT_DATABASE_NAME);
  const before = Array.from(await database.historyRevision());
  expect(await database.initialRestoreIsEligible()).toBe(true);
  database.close();

  await expect(Promise.all([listVaults(), listVaults()])).resolves.toEqual([[], []]);

  const reopened = await openVaultDatabase(PRIMARY_VAULT_DATABASE_NAME);
  try {
    expect(await reopened.initialRestoreIsEligible()).toBe(true);
    expect(Array.from(await reopened.historyRevision())).toEqual(before);
  } finally {
    reopened.close();
  }
});

it("commits the migration history with the first vault", async () => {
  const password = "synthetic-vault-password";
  let checks = 0;
  await expect(
    createVault(password, "Cancelled", () => {
      checks += 1;
      if (checks > 1) throw new Error("Cancelled");
    })
  ).rejects.toThrow("Cancelled");
  const pristine = await openVaultDatabase(PRIMARY_VAULT_DATABASE_NAME);
  expect(await pristine.initialRestoreIsEligible()).toBe(true);
  pristine.close();

  const created = await createVault(password, "First");
  await created.close();
  const [identity] = await listVaults();
  if (!identity) throw new Error("Expected the first vault");
  const reopened = await unlockVault(password, identity);
  expect(reopened.id).toBe(created.id);
  await reopened.close();

  const database = await Database.open(PRIMARY_VAULT_DATABASE_NAME);
  const client = database.client();
  try {
    expect(await client.migrate(vaultMigrations)).toEqual({
      currentVersion: 1,
      appliedVersions: [],
    });
  } finally {
    client.close();
    database.close();
  }
}, 20000);

it("refuses a vault created from different SQL without modifying it", async () => {
  const database = await Database.open(PRIMARY_VAULT_DATABASE_NAME);
  const client = database.client();
  try {
    await client.migrate(changedMigrations(vaultMigrations));
    const before = await database.historyRevision();
    await expect(listVaults()).rejects.toThrow(
      /^Unsupported Password Manager data format\. Keep your data\. To start over, reset Password Manager site data or use a new browser profile\.$/
    );
    expect(await database.historyRevision()).toEqual(before);
  } finally {
    client.close();
    database.close();
  }
});

it("does not blame the stored data for an invalid migration file", async () => {
  const database = await Database.open(PRIMARY_VAULT_DATABASE_NAME);
  const client = database.client();
  try {
    await client.migrate(vaultMigrations);
    await expect(
      openMigratedDatabase(PRIMARY_VAULT_DATABASE_NAME, { "invalid.sql": "SELECT 1" })
    ).rejects.toThrow(MigrationError);
  } finally {
    client.close();
    database.close();
  }
});

it("refuses the retired account-key vault format without modifying it", async () => {
  const database = await openVaultDatabase(PRIMARY_VAULT_DATABASE_NAME);
  const client = database.client();
  try {
    await client.executeRaw(`
      CREATE TABLE IF NOT EXISTS vaults (
        id TEXT PRIMARY KEY,
        salt TEXT NOT NULL,
        iv TEXT NOT NULL,
        created_at TEXT NOT NULL,
        authentication TEXT NOT NULL,
        status TEXT NOT NULL DEFAULT 'ready'
      )
    `);
    await client.executeRaw(`
      INSERT INTO vaults (id, salt, iv, created_at, authentication, status) VALUES (
        '12345678-1234-4234-8234-123456789abc',
        'retained-salt',
        'retained-iv',
        '2026-01-01T00:00:00.000Z',
        '{}',
        'ready'
      )
    `);
  } finally {
    client.close();
    database.close();
  }

  async function snapshot() {
    // Read the retained store directly: the refused format cannot open through the validated path.
    const retained = await Database.open(PRIMARY_VAULT_DATABASE_NAME);
    const retainedClient = retained.client();
    try {
      return {
        tables: await retainedClient.executeRaw("SELECT * FROM tables ORDER BY name"),
        fields: await retainedClient.executeRaw(
          "SELECT * FROM table_fields ORDER BY table, position"
        ),
        vaults: await retainedClient.executeRaw("SELECT * FROM vaults"),
        revision: await retained.historyRevision(),
      };
    } finally {
      retainedClient.close();
      retained.close();
    }
  }

  const before = await snapshot();
  await expect(listVaults()).rejects.toThrow(
    "Unsupported Password Manager data format. Keep your data."
  );
  expect(await snapshot()).toEqual(before);
});
