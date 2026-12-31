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

test("read snapshots avoid table-existence probes and multi-row writes batch without per-key readonly pre-reads", async ({
  page,
}) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
  const result = await page.evaluate(async () => {
    const measureTx = async <T>(run: () => Promise<T>) => {
      const original = IDBDatabase.prototype.transaction;
      const stats = {
        readonly: 0,
        readwrite: 0,
        tablesStoreTouches: 0,
        readonlyTablesTouches: 0,
        metaOnlyInspect: 0,
        pointGetsOnRecordsInReadonly: 0,
      };
      const toBytes = (part: unknown) => {
        if (part instanceof Uint8Array) return part;
        if (ArrayBuffer.isView(part)) {
          return new Uint8Array(part.buffer, part.byteOffset, part.byteLength);
        }
        if (part instanceof ArrayBuffer) return new Uint8Array(part);
        return null;
      };
      const originalGetAllKeys = IDBObjectStore.prototype.getAllKeys;
      IDBObjectStore.prototype.getAllKeys = function (query, count) {
        if (
          this.name === "records" &&
          this.transaction.mode === "readonly" &&
          query instanceof IDBKeyRange &&
          !query.lowerOpen &&
          !query.upperOpen &&
          Array.isArray(query.lower) &&
          Array.isArray(query.upper) &&
          query.lower.length === 2 &&
          query.upper.length === 2 &&
          query.lower[0] === "items" &&
          query.upper[0] === "items"
        ) {
          const lower = toBytes(query.lower[1]);
          const upper = toBytes(query.upper[1]);
          if (
            lower !== null &&
            upper !== null &&
            lower.byteLength === upper.byteLength &&
            lower.every((byte, idx) => byte === upper[idx])
          ) {
            stats.pointGetsOnRecordsInReadonly++;
          }
        }
        return originalGetAllKeys.call(this, query, count);
      };
      IDBDatabase.prototype.transaction = function (storeNames, mode, options) {
        const names =
          typeof storeNames === "string"
            ? [storeNames]
            : Array.isArray(storeNames)
              ? storeNames
              : Array.from(storeNames);
        const txMode = mode ?? "readonly";
        if (txMode === "readwrite") stats.readwrite++;
        else stats.readonly++;
        if (names.includes("tables")) {
          stats.tablesStoreTouches++;
          if (txMode === "readonly") stats.readonlyTablesTouches++;
        }
        if (names.length === 1 && names[0] === "meta") stats.metaOnlyInspect++;
        return original.call(this, storeNames, mode, options);
      };
      try {
        const value = await run();
        return { stats, value };
      } finally {
        IDBDatabase.prototype.transaction = original;
        IDBObjectStore.prototype.getAllKeys = originalGetAllKeys;
      }
    };

    const db = await window.sql.Database.open("transaction-cost-batching");
    const empty = await window.sql.Database.open("transaction-cost-empty");
    const client = db.client();
    let commits = 0;
    let notify: (() => void) | undefined;
    const waitCommit = () =>
      new Promise<void>((resolve) => {
        notify = resolve;
      });
    let stop: (() => void) | undefined;
    try {
      await client.executeRaw(
        "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT);" +
          "INSERT INTO items (label) VALUES ('seed')"
      );

      const readStats = await measureTx(async () => {
        const rows = await client.executeRaw("SELECT id, label FROM items");
        const initialized = await empty.isSchemaInitialized(
          "CREATE TABLE items (id UUID PRIMARY KEY)"
        );
        return { rows: rows[0].rows.length, initialized };
      });

      const baseline = waitCommit();
      stop = db.onCommit(() => {
        commits++;
        notify?.();
      });
      // Drain the initial onCommit revision read before measuring batchStats.
      await new Promise((resolve) => setTimeout(resolve, 20));
      void baseline;
      commits = 0;

      const inserted = waitCommit();
      const values = Array.from({ length: 25 }, (_, i) => `('r${i}')`).join(",");
      const batchStats = await measureTx(() =>
        client.executeRaw(`INSERT INTO items (label) VALUES ${values}`)
      );
      await inserted;
      const commitsAfterInsert = commits;

      commits = 0;
      const noopStats = await measureTx(() =>
        client.executeRaw("DELETE FROM items WHERE label = 'nonexistent'")
      );
      await new Promise((resolve) => setTimeout(resolve, 20));
      const commitsAfterNoop = commits;

      const followed = waitCommit();
      const followUp = await measureTx(() =>
        client.executeRaw("INSERT INTO items (label) VALUES ('after-noop')")
      );
      await followed;
      const commitsAfterFollowUp = commits;

      const tx = await client.transaction();
      const txValues = Array.from(
        { length: 30 },
        (_, i) => `('tx-${String(i).padStart(2, "0")}')`
      ).join(",");
      await tx.executeRaw(`INSERT INTO items (label) VALUES ${txValues}`);
      await tx.executeRaw("UPDATE items SET label = 'tx-05-u' WHERE label = 'tx-05'");
      await tx.executeRaw("UPDATE items SET label = 'tx-15-u' WHERE label = 'tx-15'");
      await tx.executeRaw("DELETE FROM items WHERE label = 'tx-10'");
      const insideRows = (
        await tx.executeRaw("SELECT label FROM items WHERE label LIKE 'tx-%' ORDER BY label")
      )[0].rows.map((row) => (row[0] as { type: "text"; value: string }).value);
      await tx.commit();
      const outsideRows = (
        await client.executeRaw("SELECT label FROM items WHERE label LIKE 'tx-%' ORDER BY label")
      )[0].rows.map((row) => (row[0] as { type: "text"; value: string }).value);

      return {
        readStats,
        batchStats: batchStats.stats,
        commitsAfterInsert,
        noopStats: noopStats.stats,
        commitsAfterNoop,
        followUp: followUp.stats,
        commitsAfterFollowUp,
        insideRows,
        outsideRows,
      };
    } finally {
      stop?.();
      client.close();
      empty.close();
      db.close();
    }
  });
  console.log(
    JSON.stringify({
      read: result.readStats.stats,
      batch: result.batchStats,
      noop: result.noopStats,
      followUp: result.followUp,
    })
  );

  expect(result.readStats.value).toEqual({ rows: 1, initialized: false });
  expect(result.readStats.stats.readwrite).toBe(0);
  expect(result.readStats.stats.tablesStoreTouches).toBe(0);
  expect(result.readStats.stats.metaOnlyInspect).toBe(0);

  expect(result.batchStats.readwrite).toBe(1);
  expect(result.batchStats.tablesStoreTouches).toBe(1);
  expect(result.batchStats.readonlyTablesTouches).toBe(0);
  // 25 rows * 5 exact point reads inside sql-engine/automerge (metadata_deleted x4 + merge_row changes.get);
  // btree-indexeddb Transaction::insert adds 0 per-key readonly pre-reads (previously 150).
  expect(result.batchStats.pointGetsOnRecordsInReadonly).toBeGreaterThan(0);
  expect(result.batchStats.pointGetsOnRecordsInReadonly).toBeLessThanOrEqual(125);
  expect(result.commitsAfterInsert).toBe(1);

  expect(result.commitsAfterNoop).toBe(0);
  expect(result.commitsAfterFollowUp).toBe(1);
  expect(result.followUp.readwrite).toBe(1);

  expect(result.insideRows).toHaveLength(29);
  expect(result.insideRows).toContain("tx-05-u");
  expect(result.insideRows).toContain("tx-15-u");
  expect(result.insideRows).not.toContain("tx-10");
  expect(result.outsideRows).toEqual(result.insideRows);
});
