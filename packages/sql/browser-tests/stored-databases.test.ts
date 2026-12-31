import { expect, test } from "./test.js";

test.beforeEach(async ({ page }) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
});

test("lists and deletes a stored database with its synchronization state", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const settled = <T>(request: IDBRequest<T>) =>
      new Promise<T>((resolve, reject) => {
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
      });
    const store = async (name: string, stores: string[], pending: boolean) => {
      const request = indexedDB.open(name, 1);
      request.onupgradeneeded = () => {
        for (const store of stores) request.result.createObjectStore(store);
        if (pending) request.transaction?.objectStore("publication").put(1, "key");
      };
      (await settled(request)).close();
    };
    const failure = (work: Promise<void>) =>
      work.then(
        () => undefined,
        (cause: Error) => cause.message
      );
    const names = async () => (await indexedDB.databases()).map(({ name }) => name).sort();

    for (const name of ["notes", "notes.other"]) {
      const database = await Database.open(name);
      const client = database.client();
      await client.executeRaw("CREATE TABLE items (id INTEGER PRIMARY KEY)");
      client.close();
      database.close();
    }
    const candidate = (name: string) =>
      `ofdb:sql:of:sql:publication:${JSON.stringify([name, "scope", "key"])}:operation`;
    await store(candidate("notes"), ["data"], false);
    await store(candidate("notes.other"), ["data"], false);
    await store("of:sql:sync:notes", ["publication"], true);
    const listed = (await Database.list()).sort();
    const pending = await failure(Database.delete("notes"));
    const kept = await names();

    await settled(indexedDB.deleteDatabase("of:sql:sync:notes"));
    await store("of:sql:sync:notes", ["publication"], false);
    const open = await settled(indexedDB.open("ofdb:sql:notes"));
    const blocked = await failure(Database.delete("notes"));
    open.close();
    await Database.delete("notes");
    return { listed, pending, kept: kept.length, blocked, left: await names() };
  });
  expect(result.listed).toEqual(["notes", "notes.other"]);
  expect(result.pending).toContain("pending synchronization publication");
  expect(result.kept).toBe(5);
  expect(result.blocked).toContain("still open");
  expect(result.left).toHaveLength(2);
  expect(result.left.every((name) => name?.includes("notes.other"))).toBe(true);
});
