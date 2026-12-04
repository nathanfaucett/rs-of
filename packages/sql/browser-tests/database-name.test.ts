import { expect, test } from "./test.js";

test.beforeEach(async ({ page }) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
});

test("Database.open accepts slugs and rejects unsafe names before IndexedDB", async ({
  page,
}) => {
  const result = await page.evaluate(async () => {
    const originalOpen = Object.getOwnPropertyDescriptor(indexedDB, "open");
    const open = indexedDB.open.bind(indexedDB);
    const opened: string[] = [];
    Object.defineProperty(indexedDB, "open", {
      configurable: true,
      value(name: string, version?: number) {
        opened.push(name);
        return open(name, version);
      },
    });

    const invalid = [
      "",
      "contains space",
      "tab\tname",
      "escaped%2Fname",
      "path/name",
      "../path",
    ];
    const acceptedInvalid: string[] = [];
    try {
      for (const name of invalid) {
        try {
          const database = await window.sql.Database.open(name);
          acceptedInvalid.push(name);
          database.close();
        } catch {
          // The public open seam must reject invalid names.
        }
      }
      const openedForInvalidNames = opened.length;
      const accepted: string[] = [];
      for (const name of ["main-db", "core", "password-manager-v2"]) {
        const database = await window.sql.Database.open(name);
        accepted.push(database.storageName ?? "");
        database.close();
      }
      return { acceptedInvalid, accepted, openedForInvalidNames };
    } finally {
      if (originalOpen) Object.defineProperty(indexedDB, "open", originalOpen);
      else Reflect.deleteProperty(indexedDB, "open");
    }
  });

  expect(result).toEqual({
    acceptedInvalid: [],
    accepted: ["main-db", "core", "password-manager-v2"],
    openedForInvalidNames: 0,
  });
});
