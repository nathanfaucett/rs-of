import { expect, test } from "./test.js";

test.beforeEach(async ({ page }) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
});

test("checking the schema of a fresh database does not retain SQL history", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const database = await Database.open("schema-initialization-empty");
    try {
      const before = Array.from(await database.historyRevision());
      const initialized = await database.isSchemaInitialized(
        "CREATE TABLE vaults (id INTEGER PRIMARY KEY)"
      );
      const after = Array.from(await database.historyRevision());
      return {
        initialized,
        eligible: await database.initialRestoreIsEligible(),
        before,
        after,
      };
    } finally {
      database.close();
    }
  });

  expect(result.initialized).toBe(false);
  expect(result.eligible).toBe(true);
  expect(result.after).toEqual(result.before);
});

test("commits a fresh schema and its first write together", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const database = await Database.open("schema-initialization-first-write");
    const schema = "CREATE TABLE vaults (id INTEGER PRIMARY KEY, name TEXT NOT NULL)";
    try {
      await database.withSchemaTransaction(schema, async (transaction) => {
        await transaction.executeRaw("INSERT INTO vaults VALUES (1, 'restored vault')");
      });
      const client = database.client();
      try {
        return {
          initialized: await database.isSchemaInitialized(schema),
          vaults: await client.execute("SELECT id, name FROM vaults", (row) => ({
            id: row.id,
            name: row.name,
          })),
        };
      } finally {
        client.close();
      }
    } finally {
      database.close();
    }
  });

  expect(result).toEqual({
    initialized: true,
    vaults: [
      {
        id: { type: "integer", value: "1" },
        name: { type: "text", value: "restored vault" },
      },
    ],
  });
});

test("a failed first write leaves both schema and data uncommitted", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const database = await Database.open("schema-initialization-failed-write");
    const schema = "CREATE TABLE vaults (id INTEGER PRIMARY KEY)";
    try {
      const before = Array.from(await database.historyRevision());
      window.faults.failNextCommit("abort");
      const error = await database
        .withSchemaTransaction(schema, (transaction) =>
          transaction.executeRaw("INSERT INTO vaults VALUES (1)")
        )
        .then(
          () => null,
          (cause: unknown) => String(cause)
        );
      return {
        error,
        initialized: await database.isSchemaInitialized(schema),
        eligible: await database.initialRestoreIsEligible(),
        before,
        after: Array.from(await database.historyRevision()),
      };
    } finally {
      database.close();
    }
  });

  expect(result.error).toContain("commit failed");
  expect(result.initialized).toBe(false);
  expect(result.eligible).toBe(true);
  expect(result.after).toEqual(result.before);
});
