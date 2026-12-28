import { expect, test } from "./test.js";

// What this test measures:
//   A selective SQL point read and a point edit each issue the same number of
//   IndexedDB getAll requests and touch the same number of records at both 2×
//   and 20× unrelated rows and history. This verifies the structural invariant
//   that selective operations do not scale with unrelated data.
//
// What this test does NOT measure:
//   Absolute latency, bytes transferred, or memory use in a production build.
//   Cold and warm Logger/Password Manager open times, real-device IDB
//   throughput, and cross-browser behavior are outside the automated suite.
//   Those require a running production build and manual instrumentation.

test("selective SQL work stays constant as unrelated rows and history grow", async ({ page }) => {
  test.setTimeout(90_000);
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
  const measurements = await page.evaluate(async () => {
    const measure = async (
      client: ReturnType<Awaited<ReturnType<typeof window.sql.Database.open>>["client"]>,
      sql: string
    ) => {
      const original = IDBObjectStore.prototype.getAll;
      const work = { unbounded: 0, requests: 0, records: 0, bytes: 0 };
      IDBObjectStore.prototype.getAll = function (...args) {
        const request = original.apply(this, args);
        if (this.name === "records") {
          if (args[0] == null) work.unbounded++;
          work.requests++;
          request.addEventListener("success", () => {
            for (const value of request.result) {
              work.records++;
              work.bytes += value.byteLength;
            }
          });
        }
        return request;
      };
      try {
        const start = performance.now();
        const result = await client.executeRaw(sql);
        return { work, ms: performance.now() - start, result };
      } finally {
        IDBObjectStore.prototype.getAll = original;
      }
    };
    const results = [];
    for (const size of [2, 20]) {
      const db = await window.sql.Database.open(`transaction-cost-${size}`);
      const client = db.client();
      await client.executeRaw(
        "CREATE TABLE target (id INTEGER PRIMARY KEY, value TEXT);" +
          "CREATE TABLE unrelated (id INTEGER PRIMARY KEY, value TEXT);" +
          "INSERT INTO target VALUES (1, 'before')"
      );
      const rows = Array.from({ length: size }, (_, i) => {
        return `(${i + 1}, 'first')`;
      });
      await client.executeRaw(`INSERT INTO unrelated VALUES ${rows.join(",")}`);
      await client.executeRaw("UPDATE unrelated SET value = 'second' WHERE value = 'first'");
      const read = await measure(client, "SELECT value FROM target WHERE id = 1");
      const edit = await measure(client, "UPDATE target SET value = 'after' WHERE id = 1");
      const updated = await client.executeRaw("SELECT value FROM target WHERE id = 1");
      results.push({ read, edit, updated });
      client.close();
      db.close();
    }
    return results;
  });
  console.log(JSON.stringify(measurements));
  for (const { read, edit, updated } of measurements) {
    expect(read.result[0].rows).toEqual([[{ type: "text", value: "before" }]]);
    expect(updated[0].rows).toEqual([[{ type: "text", value: "after" }]]);
    expect(read.work.unbounded).toBe(0);
    expect(edit.work.unbounded).toBe(0);
  }
  for (const operation of ["read", "edit"] as const) {
    expect(measurements[1][operation].work.requests).toBe(measurements[0][operation].work.requests);
    expect(measurements[1][operation].work.records).toBe(measurements[0][operation].work.records);
  }
});
