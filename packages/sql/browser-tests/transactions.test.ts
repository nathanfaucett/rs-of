import { expect, test } from "./test.js";

test.beforeEach(async ({ page }) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
});

test("atomic commit, rollback, stale writers and consumed handles survive page restart", async ({
  page,
}) => {
  const before = await page.evaluate(async () => {
    const { Database, CommitError } = window.sql;
    const db = await Database.open("transactions");
    const client = db.client();
    await client.executeRaw("CREATE TABLE items (id INTEGER PRIMARY KEY, text TEXT)");
    const tx = await client.transaction();
    await tx.executeRaw("INSERT INTO items VALUES (1,'YWJj')");
    await tx.executeRaw("INSERT INTO items VALUES (2,'')");
    const invisible = await client.executeRaw("SELECT id FROM items");
    await tx.commit();
    const rollback = await client.transaction();
    await rollback.executeRaw("DELETE FROM items; INSERT INTO items VALUES (3,'discard')");
    await rollback.rollback();
    const stale = await client.transaction();
    await stale.executeRaw("INSERT INTO items VALUES (4,'stale')");
    await client.executeRaw("INSERT INTO items VALUES (5,'winner')");
    const staleRead = await client.transaction();
    const snapshot = await staleRead.executeRaw("SELECT id FROM items ORDER BY id");
    await new Promise((resolve) => setTimeout(resolve, 0));
    const repeated = await staleRead.executeRaw("SELECT id FROM items ORDER BY id");
    await client.executeRaw("INSERT INTO items VALUES (6,'later')");
    const readConflict = await staleRead.executeRaw("SELECT id FROM items ORDER BY id").then(
      () => false,
      (error) => error instanceof window.sql.SqlError && error.kind === "storage"
    );
    staleRead.close();
    const conflict = await stale.commit().then(
      () => undefined,
      (error) => ({
        typed: error instanceof CommitError,
        outcome: error instanceof CommitError ? error.outcome : undefined,
      })
    );
    let consumed = 0;
    for (const transaction of [tx, rollback, stale]) {
      try {
        await transaction.commit();
      } catch (error) {
        if (/closed/.test(String(error))) consumed++;
      }
      transaction.close();
    }
    client.close();
    db.close();
    return {
      invisible,
      snapshot: snapshot[0].rows,
      repeated: repeated[0].rows,
      readConflict,
      conflict,
      consumed,
    };
  });
  expect(before.invisible[0].rows).toEqual([]);
  expect(before.snapshot).toEqual([
    [{ type: "integer", value: "1" }],
    [{ type: "integer", value: "2" }],
    [{ type: "integer", value: "5" }],
  ]);
  expect(before.repeated).toEqual(before.snapshot);
  expect(before.readConflict).toBe(true);
  expect(before.conflict).toEqual({ typed: true, outcome: "unknown" });
  expect(before.consumed).toBe(3);
  await page.reload();
  await page.waitForFunction(() => "sql" in window);
  const rows = await page.evaluate(async () => {
    const db = await window.sql.Database.open("transactions");
    const client = db.client();
    try {
      return await client.executeRaw("SELECT id,text FROM items ORDER BY id");
    } finally {
      client.close();
      db.close();
    }
  });
  expect(rows[0].rows).toEqual([
    [
      { type: "integer", value: "1" },
      { type: "text", value: "YWJj" },
    ],
    [
      { type: "integer", value: "2" },
      { type: "text", value: "" },
    ],
    [
      { type: "integer", value: "5" },
      { type: "text", value: "winner" },
    ],
    [
      { type: "integer", value: "6" },
      { type: "text", value: "later" },
    ],
  ]);
});

for (const mode of ["throw", "abort"]) {
  test(`native ${mode === "throw" ? "quota denial" : "transaction abort"} rejects atomically and releases handles`, async ({
    page,
  }) => {
    const result = await page.evaluate(async (mode) => {
      const { Database, CommitError } = window.sql;
      const db = await Database.open(`failure-${mode}`);
      const client = db.client();
      await client.executeRaw("CREATE TABLE items (id INTEGER PRIMARY KEY)");
      const tx = await client.transaction();
      await tx.executeRaw(
        "CREATE TABLE extra (id INTEGER PRIMARY KEY);" +
          "CREATE INDEX items_lookup ON items (id);" +
          "INSERT INTO extra VALUES (1); INSERT INTO items VALUES (1), (2)"
      );
      window.faults.failNextCommit(mode);
      const failure = await tx.commit().then(
        () => undefined,
        (error) => ({
          typed: error instanceof CommitError,
          outcome: error instanceof CommitError ? error.outcome : undefined,
        })
      );
      tx.close();
      client.close();
      db.close();
      const reopened = await Database.open(`failure-${mode}`);
      const reader = reopened.client();
      try {
        const rows = await reader.executeRaw("SELECT id FROM items");
        // Both catalog changes must be available to make again after the failed commit.
        await reader.executeRaw(
          "CREATE TABLE extra (id INTEGER PRIMARY KEY); CREATE INDEX items_lookup ON items (id)"
        );
        return { failure, rows };
      } finally {
        reader.close();
        reopened.close();
      }
    }, mode);
    expect(result.failure).toEqual({ typed: true, outcome: "unknown" });
    expect(result.rows[0].rows).toEqual([]);
  });
}

test("storage denial and incompatible open reject, preserve data, and permit retry", async ({
  page,
}) => {
  const result = await page.evaluate(async () => {
    const { Database, SqlError } = window.sql;
    const { denyOpen, malformed, sentinel } = window.faults;
    denyOpen();
    let denied = false;
    try {
      await Database.open("denied");
    } catch (error) {
      denied = error instanceof SqlError;
    }
    const retried = await Database.open("denied");
    retried.close();
    await malformed("incompatible", "sql", "format");
    let incompatible = false;
    try {
      await Database.open("incompatible");
    } catch (error) {
      incompatible = error instanceof SqlError;
    }
    return {
      denied,
      incompatible,
      sentinel: await sentinel("incompatible", "sql"),
    };
  });
  expect(result).toEqual({
    denied: true,
    incompatible: true,
    sentinel: "preserve-me",
  });
});

test("close during an in-flight call defers free and concurrent transaction calls fail safely", async ({
  page,
}) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const db = await Database.open("busy");
    const client = db.client();
    await client.executeRaw("CREATE TABLE items (id INTEGER PRIMARY KEY)");
    const tx = await client.transaction();
    const execution = tx.executeRaw("INSERT INTO items VALUES (1)");
    const overlap = [tx.executeRaw("SELECT id FROM items"), tx.commit(), tx.rollback()];
    tx.close();
    const errors = await Promise.all(
      overlap.map((call) =>
        call.then(
          () => "unexpected success",
          (error: unknown) => String(error)
        )
      )
    );
    await execution;
    const rows = await client.executeRaw("SELECT id FROM items");
    const pending = client.executeRaw("SELECT id FROM items");
    client.close();
    db.close();
    await pending;
    return { errors, rows };
  });
  expect(result.errors).toHaveLength(3);
  expect(result.errors.every((error: string) => /busy/.test(error))).toBe(true);
  expect(result.rows[0].rows).toEqual([]);
});

for (const stage of ["before-commit", "after-native-commit"]) {
  test(`page interruption ${stage} is reconciled on reopen`, async ({ page }) => {
    await page.evaluate(async (stage) => {
      const db = await window.sql.Database.open("interrupted");
      const client = db.client();
      await client.executeRaw("CREATE TABLE items (id INTEGER PRIMARY KEY)");
      const tx = await client.transaction();
      await tx.executeRaw("INSERT INTO items VALUES (1); INSERT INTO items VALUES (2)");
      window.pendingTransaction = tx;
      if (stage === "after-native-commit") {
        const hold = window.faults.holdNextCompletion("readwrite");
        window.pendingCommit = tx.commit();
        await hold.completed;
      }
    }, stage);
    await page.reload();
    await page.waitForFunction(() => "sql" in window);
    const rows = await page.evaluate(async () => {
      const db = await window.sql.Database.open("interrupted");
      const client = db.client();
      try {
        return await client.executeRaw("SELECT id FROM items ORDER BY id");
      } finally {
        client.close();
        db.close();
      }
    });
    expect(rows[0].rows).toEqual(
      stage === "before-commit"
        ? []
        : [[{ type: "integer", value: "1" }], [{ type: "integer", value: "2" }]]
    );
  });
}

test("commit deadline reports unknown after durable completion", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { Database, CommitError } = window.sql;
    const db = await Database.open("commit-deadline");
    const client = db.client();
    const timed = client.withDeadline(500n);
    try {
      await client.executeRaw("CREATE TABLE items (id INTEGER PRIMARY KEY)");
      const tx = await timed.transaction();
      await tx.executeRaw("INSERT INTO items VALUES (1)");
      const hold = window.faults.holdNextCompletion("readwrite");
      try {
        const pending = tx.commit().catch((error: unknown) => {
          if (!(error instanceof CommitError)) throw error;
          return { kind: error.kind, outcome: error.outcome };
        });
        await hold.completed;
        const failure = await pending;
        const reopened = await Database.open("commit-deadline");
        const reader = reopened.client();
        try {
          const rows = await reader.executeRaw("SELECT id FROM items");
          return { failure, rows: rows[0].rows };
        } finally {
          reader.close();
          reopened.close();
        }
      } finally {
        hold.release();
        tx.close();
      }
    } finally {
      timed.close();
      client.close();
      db.close();
    }
  });
  expect(result).toEqual({
    failure: { kind: "timeout", outcome: "unknown" },
    rows: [[{ type: "integer", value: "1" }]],
  });
});

test("an autocommit read succeeds while other commits land", async ({ page }) => {
  // 600 rows give a multi-page read. Their insert alone can exceed the default limit on a loaded host.
  test.slow();
  const rows = await page.evaluate(async () => {
    const { Database } = window.sql;
    const db = await Database.open("read-during-commits");
    const other = await Database.open("read-during-commits");
    const writer = other.client();
    const reader = db.client();
    await writer.executeRaw("CREATE TABLE items (id INTEGER PRIMARY KEY, text TEXT)");
    const values = Array.from({ length: 600 }, (_, id) => `(${id},'YQ==')`).join(",");
    await writer.executeRaw(`INSERT INTO items VALUES ${values}`);
    // Read until the commit settles, so that the commit lands inside one of the reads.
    let settled = false;
    const write = (async () => {
      for (let id = 600; id < 605; id++)
        await writer.executeRaw(`INSERT INTO items VALUES (${id},'YQ==')`);
      settled = true;
    })();
    let count = 0;
    const failures: string[] = [];
    while (!settled) {
      try {
        count = (await reader.executeRaw("SELECT id FROM items"))[0].rows.length;
      } catch (error) {
        failures.push(String(error));
      }
    }
    await write;
    writer.close();
    reader.close();
    db.close();
    other.close();
    return { count, failures };
  });
  expect(rows.failures).toEqual([]);
  expect(rows.count).toBeGreaterThanOrEqual(600);
});
