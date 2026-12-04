// @vitest-environment playwright
import { afterEach, expect, it } from "vitest";
import { clearStorage } from "../../test/utils";
import { VAULT_SCHEMA } from "./storage/schema";
import { openSharedDatabase } from "./storage/shared-database";
import { listVaults } from "./vault";

afterEach(async () => {
  await clearStorage();
});

it("lists an empty store repeatedly without retaining SQL history", async () => {
  const database = await openSharedDatabase();
  const before = Array.from(await database.historyRevision());
  expect(await database.isSchemaInitialized(VAULT_SCHEMA)).toBe(false);
  database.close();

  await expect(Promise.all([listVaults(), listVaults()])).resolves.toEqual([[], []]);

  const reopened = await openSharedDatabase();
  try {
    expect(await reopened.isSchemaInitialized(VAULT_SCHEMA)).toBe(false);
    expect(Array.from(await reopened.historyRevision())).toEqual(before);
  } finally {
    reopened.close();
  }
});

it("rejects an unsupported versioned store without modifying it", async () => {
  const database = await openSharedDatabase();
  const client = database.client();
  try {
    await client.executeRaw(`
      CREATE TABLE vaults (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        salt TEXT NOT NULL,
        iv TEXT NOT NULL,
        created_at TEXT NOT NULL,
        authentication TEXT,
        status TEXT NOT NULL DEFAULT 'ready',
        migrated INTEGER NOT NULL DEFAULT 1
      );
      INSERT INTO vaults VALUES (
        '12345678-1234-4234-8234-123456789abc',
        'Retained vault',
        'retained-salt',
        'retained-iv',
        '2026-01-01T00:00:00.000Z',
        NULL,
        'ready',
        0
      )
    `);
  } finally {
    client.close();
    database.close();
  }

  async function snapshot() {
    const retained = await openSharedDatabase();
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
  await expect(listVaults()).rejects.toThrow();
  expect(await snapshot()).toEqual(before);
});
