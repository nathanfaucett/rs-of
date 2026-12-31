import { expect, test } from "./test.js";

test.beforeEach(async ({ page }) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
});

test("explicit migrations initialize, upgrade, skip work and survive reopen", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const db = await Database.open("migrations");
    const client = db.client();
    try {
      const empty = await client.migrate({});
      const absent = await client.executeRaw(
        "SELECT name FROM tables WHERE name = '_ofdb_migrations'"
      );
      const initial = {
        "1_m1.sql":
          "CREATE TABLE items (id INTEGER PRIMARY KEY, amount INTEGER); INSERT INTO items VALUES (1,10)",
      };
      const plan = {
        ...initial,
        "2_m2.sql":
          "ALTER TABLE items ADD COLUMN note TEXT DEFAULT 'kept'; UPDATE items SET amount = 20",
      };
      const initialized = await client.migrate(initial);
      const upgraded = await client.migrate(plan);
      await client.executeRaw("UPDATE items SET amount = 30");
      const repeated = await client.migrate(plan);
      return { empty, absent, initialized, upgraded, repeated, plan };
    } finally {
      client.close();
      db.close();
    }
  });
  expect(result.empty).toEqual({ currentVersion: 0, appliedVersions: [] });
  expect(result.absent[0].rows).toEqual([]);
  expect(result.initialized).toEqual({
    currentVersion: 1,
    appliedVersions: [1],
  });
  expect(result.upgraded).toEqual({ currentVersion: 2, appliedVersions: [2] });
  expect(result.repeated).toEqual({ currentVersion: 2, appliedVersions: [] });
  await page.reload();
  await page.waitForFunction(() => "sql" in window);
  const reopened = await page.evaluate(async (plan) => {
    const db = await window.sql.Database.open("migrations");
    const client = db.client();
    try {
      return {
        result: await client.migrate(plan),
        rows: await client.executeRaw("SELECT amount,note FROM items"),
      };
    } finally {
      client.close();
      db.close();
    }
  }, result.plan);
  expect(reopened.result).toEqual({ currentVersion: 2, appliedVersions: [] });
  expect(reopened.rows[0].rows).toEqual([
    [
      { type: "integer", value: "30" },
      { type: "text", value: "kept" },
    ],
  ]);
});

test("a failed batch rolls back schema, data and history and stops later work", async ({
  page,
}) => {
  const result = await page.evaluate(async () => {
    const { Database, MigrationError } = window.sql;
    const db = await Database.open("migration-rollback");
    const client = db.client();
    const initial = {
      "1_m1.sql":
        "CREATE TABLE items (id INTEGER PRIMARY KEY, amount INTEGER); INSERT INTO items VALUES (1,10)",
    };
    try {
      const failure = await client
        .migrate({
          ...initial,
          "2_m2.sql":
            "UPDATE items SET amount = 99; CREATE TABLE discarded (id INTEGER PRIMARY KEY); INSERT INTO missing VALUES ('private-value')",
          "3_m3.sql": "CREATE TABLE later (id INTEGER PRIMARY KEY)",
        })
        .then(
          () => undefined,
          (error) => {
            if (!(error instanceof MigrationError)) throw error;
            return {
              typed: true,
              version: error.version,
              phase: error.phase,
              kind: error.kind,
              outcome: error.outcome,
              message: String(error),
            };
          }
        );
      const rows = await client.executeRaw("SELECT amount FROM items");
      const tables = await client.executeRaw(
        "SELECT name FROM tables WHERE name = 'discarded' OR name = 'later'"
      );
      const history = await client.executeRaw("SELECT version FROM _ofdb_migrations");
      const resumed = await client.migrate({
        ...initial,
        "2_m2.sql": "UPDATE items SET amount = 20",
      });
      return { failure, rows, tables, history, resumed };
    } finally {
      client.close();
      db.close();
    }
  });
  expect(result.failure).toMatchObject({
    typed: true,
    version: 2,
    phase: "Execute",
    kind: "rejected",
    outcome: undefined,
  });
  expect(result.failure?.message).not.toContain("private-value");
  expect(result.failure?.message).not.toContain("INSERT");
  expect(result.rows[0].rows).toEqual([[{ type: "integer", value: "10" }]]);
  expect(result.tables[0].rows).toEqual([]);
  expect(result.history[0].rows).toEqual([[{ type: "integer", value: "1" }]]);
  expect(result.resumed).toEqual({ currentVersion: 2, appliedVersions: [2] });
});

test("a file map runs in numeric version order", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const db = await window.sql.Database.open("migration-file-order");
    const client = db.client();
    try {
      return await client.migrate({
        "./migrations/10_add_label.sql": "ALTER TABLE entries ADD COLUMN label TEXT",
        "./migrations/2_create_entries.sql": "CREATE TABLE entries (id INTEGER PRIMARY KEY)",
      });
    } finally {
      client.close();
      db.close();
    }
  });
  expect(result).toEqual({ currentVersion: 10, appliedVersions: [2, 10] });
});

test("a transaction commits the schema and first row together", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const name = "migration-transaction";
    const files = {
      "1_create_entries.sql": "CREATE TABLE entries (id INTEGER PRIMARY KEY)",
      "2_add_text.sql": "ALTER TABLE entries ADD COLUMN text TEXT",
    };
    const inspect = async () => {
      const db = await Database.open(name);
      const client = db.client();
      try {
        const tables = await client.executeRaw(
          "SELECT name FROM tables WHERE name = 'entries' OR name = '_ofdb_migrations'"
        );
        return {
          tables: tables[0].rows.length,
          eligible: await db.initialRestoreIsEligible(),
        };
      } finally {
        client.close();
        db.close();
      }
    };
    const db = await Database.open(name);
    const client = db.client();
    const write = async () => {
      const transaction = await client.transaction();
      const migrated = await transaction.migrate(files);
      await transaction.executeRaw("INSERT INTO entries VALUES (1, 'first')");
      return { transaction, migrated };
    };
    try {
      const discarded = await write();
      const pending = await inspect();
      await discarded.transaction.rollback();
      const rolledBack = await inspect();
      const saved = await write();
      window.faults.failNextCommit("abort");
      const commitFailed = await saved.transaction.commit().then(
        () => false,
        () => true
      );
      const aborted = await inspect();
      const { transaction, migrated } = await write();
      await transaction.commit();
      return {
        pending,
        rolledBack,
        commitFailed,
        aborted,
        migrated,
        committed: await inspect(),
        repeated: await client.migrate(files),
        rows: await client.executeRaw("SELECT id, text FROM entries"),
      };
    } finally {
      client.close();
      db.close();
    }
  });
  const empty = { tables: 0, eligible: true };
  expect(result.pending).toEqual(empty);
  expect(result.rolledBack).toEqual(empty);
  expect(result.commitFailed).toBe(true);
  expect(result.aborted).toEqual(empty);
  expect(result.migrated).toEqual({ currentVersion: 2, appliedVersions: [1, 2] });
  expect(result.committed).toEqual({ tables: 2, eligible: false });
  expect(result.repeated).toEqual({ currentVersion: 2, appliedVersions: [] });
  expect(result.rows[0].rows).toEqual([
    [
      { type: "integer", value: "1" },
      { type: "text", value: "first" },
    ],
  ]);
});

test("a transaction with an incomplete migration cannot commit", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { CommitError, Database, MigrationError } = window.sql;
    const db = await Database.open("migration-transaction-failure");
    const client = db.client();
    try {
      const transaction = await client.transaction();
      const failure = await transaction
        .migrate({
          "1_create_entries.sql": "CREATE TABLE entries (id INTEGER PRIMARY KEY)",
          "2_change_history.sql": "DELETE FROM _ofdb_migrations",
        })
        .then(
          () => undefined,
          (error) => {
            if (!(error instanceof MigrationError)) throw error;
            return { phase: error.phase, version: error.version };
          }
        );
      const commit = await transaction.commit().then(
        () => undefined,
        (error) => (error instanceof CommitError ? error.kind : String(error))
      );
      return { failure, commit, eligible: await db.initialRestoreIsEligible() };
    } finally {
      client.close();
      db.close();
    }
  });
  expect(result).toEqual({
    failure: { phase: "Record", version: 2 },
    commit: "rejected",
    eligible: true,
  });
});
