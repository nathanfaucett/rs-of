import { expect, test } from "@playwright/test";

test("clients preserve JSON, deadlines, expiry, scans and explicit transactions", async ({
  page,
}, testInfo) => {
  await page.goto("/package.json");
  const entry = testInfo.project.metadata.entry as string;
  const result = await page.evaluate(async (entry) => {
    const { Database, Error: KvError } = (await import(entry)) as typeof import("../src/index.js");
    const database = await Database.open("client");
    const client = database.client();
    const clone = client.clone().withDeadline(5_000n);
    await client.set("settings:a", { list: [null, true, 1.5, "YWJj"] });
    await client.set("settings:expired", "old", Date.now() - 60_000);
    const transaction = await clone.transaction();
    await transaction.set("settings:b", "staged");
    const staged = await transaction.get("settings:b");
    const hidden = (await client.get("settings:b")) === undefined;
    await transaction.commit();
    const discarded = await clone.transaction();
    await discarded.delete("settings:a");
    await discarded.rollback();
    let wrappedError = false;
    try {
      await clone.set("settings:invalid", null, 1.5);
    } catch (error) {
      wrappedError = error instanceof KvError;
    }
    return {
      staged,
      hidden,
      prefix: await clone.scanPrefix("settings:"),
      range: await clone.scan("settings:b", "settings:c"),
      wrappedError,
    };
  }, entry);
  expect(result).toEqual({
    staged: "staged",
    hidden: true,
    prefix: [
      { key: "settings:a", value: { list: [null, true, 1.5, "YWJj"] } },
      { key: "settings:b", value: "staged" },
    ],
    range: [{ key: "settings:b", value: "staged" }],
    wrappedError: true,
  });
});

for (const finish of ["commit", "rollback"] as const) {
  test(`every transaction operation rejects after ${finish}`, async ({ page }, testInfo) => {
    await page.goto("/package.json");
    const entry = testInfo.project.metadata.entry as string;
    await page.evaluate(
      async ({ entry, finish }) => {
        const { Database, Error: KvError } = (await import(
          entry
        )) as typeof import("../src/index.js");
        const database = await Database.open("closed-transaction");
        const transaction = await database.client().transaction();
        await transaction.set("key", "staged");
        await transaction[finish]();

        const operations = {
          commit: () => transaction.commit(),
          rollback: () => transaction.rollback(),
          get: () => transaction.get("key"),
          set: () => transaction.set("key", "value"),
          setWithExpiry: () => transaction.set("key", "value", Date.now() + 60_000),
          delete: () => transaction.delete("key"),
          scan: () => transaction.scan("a", "z"),
          scanPrefix: () => transaction.scanPrefix("k"),
          scanAll: () => transaction.scanAll(),
        };
        for (const [name, run] of Object.entries(operations)) {
          try {
            await run();
          } catch (error) {
            if (error instanceof KvError && error.kind === "rejected") continue;
            throw new globalThis.Error(`${name} returned the wrong error`, { cause: error });
          }
          throw new globalThis.Error(`${name} did not reject`);
        }
      },
      { entry, finish }
    );
  });
}

test("closing KV handles lets pending calls finish and discards staged changes", async ({
  page,
}, testInfo) => {
  await page.goto("/package.json");
  const entry = testInfo.project.metadata.entry as string;
  const result = await page.evaluate(async (entry) => {
    const { Database } = (await import(entry)) as typeof import("../src/index.js");
    const database = await Database.open("close-handles");
    const client = database.client();
    const sibling = client.withDeadline(5_000n);
    database.close();
    database.close();
    const pending = client.set("committed", true);
    client.close();
    client.close();
    const closed = await client.get("committed").then(
      () => false,
      () => true
    );
    await pending;
    const tx = await sibling.transaction();
    const staged = tx.set("uncommitted", true);
    tx.close();
    tx.close();
    await staged;
    const committed = await sibling.get("committed");
    const discarded = (await sibling.get("uncommitted")) === undefined;
    sibling.close();
    return { closed, committed, discarded };
  }, entry);
  expect(result).toEqual({ closed: true, committed: true, discarded: true });
});

test("KV wrapper classifies invalid deadlines and busy or consumed transactions", async ({
  page,
}, testInfo) => {
  await page.goto("/package.json");
  const result = await page.evaluate(async (entry) => {
    const { Database, Error: KvError } = (await import(entry)) as typeof import("../src/index.js");
    const db = await Database.open("error-kinds");
    const client = db.client();
    const tx = await client.transaction();
    async function kind(operation: () => unknown) {
      try {
        await operation();
        return null;
      } catch (error) {
        return error instanceof KvError ? error.kind : String(error);
      }
    }
    try {
      const deadline = await kind(() => client.withDeadline(0n));
      const pending = tx.set("flag", true);
      const busy = await kind(() => tx.commit());
      await pending;
      await tx.commit();
      const consumed = await kind(() => tx.get("flag"));
      return { deadline, busy, consumed };
    } finally {
      tx.close();
      client.close();
      db.close();
    }
  }, testInfo.project.metadata.entry as string);
  expect(result).toEqual({ deadline: "validation", busy: "rejected", consumed: "rejected" });
});
