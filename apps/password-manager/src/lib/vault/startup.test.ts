// @vitest-environment playwright
import { Database } from "@ofsdk/sql";
import { afterEach, expect, it } from "vitest";
import { clearStorage } from "../../test/utils";
import { openVaultDatabase } from "./storage/shared-database";
import { PRIMARY_VAULT_DATABASE_NAME, VAULT_SCHEMA } from "./storage/vault-format";
import { listVaults } from "./vault";

afterEach(async () => {
  await clearStorage();
});

it("lists an empty store repeatedly without retaining SQL history", async () => {
  const database = await openVaultDatabase(PRIMARY_VAULT_DATABASE_NAME);
  const before = Array.from(await database.historyRevision());
  expect(await database.isSchemaInitialized(VAULT_SCHEMA)).toBe(false);
  database.close();

  await expect(Promise.all([listVaults(), listVaults()])).resolves.toEqual([[], []]);

  const reopened = await openVaultDatabase(PRIMARY_VAULT_DATABASE_NAME);
  try {
    expect(await reopened.isSchemaInitialized(VAULT_SCHEMA)).toBe(false);
    expect(Array.from(await reopened.historyRevision())).toEqual(before);
  } finally {
    reopened.close();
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
    "Unsupported Password Manager vault format. Keep your data and backups."
  );
  expect(await snapshot()).toEqual(before);
});
