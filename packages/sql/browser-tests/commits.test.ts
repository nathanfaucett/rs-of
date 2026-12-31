import { expect, test } from "./test.js";

test("public SQL notifies only after IndexedDB confirms changed commits", async ({ page }) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
  const result = await page.evaluate(async () => {
    const db = await window.sql.Database.open("commits");
    const writer = await window.sql.Database.open("commits");
    const client = writer.client();
    let count = 0;
    let notify: (() => void) | undefined;
    try {
      await client.executeRaw("CREATE TABLE entries (id INTEGER PRIMARY KEY)");
      const stop = db.onCommit(() => {
        count++;
        notify?.();
      });
      const next = () =>
        new Promise<void>((resolve) => {
          notify = resolve;
        });
      try {
        const rollback = await client.transaction();
        await rollback.executeRaw("INSERT INTO entries VALUES (2)");
        await rollback.rollback();
        window.faults.failNextCommit("abort");
        const aborted = await client.executeRaw("INSERT INTO entries VALUES (3)").then(
          () => false,
          () => true
        );
        await client.executeRaw("DELETE FROM entries WHERE id = 99");
        const insert = await client.transaction();
        await insert.executeRaw("INSERT INTO entries VALUES (1)");
        const hold = window.faults.holdNextCompletion("readwrite");
        const inserted = next();
        const commit = insert.commit();
        await hold.completed;
        const before = count;
        hold.release();
        await commit;
        await inserted;
        const deleted = next();
        await client.executeRaw("DELETE FROM entries WHERE id = 1");
        await deleted;
        stop();
        await client.executeRaw("INSERT INTO entries VALUES (4)");
        const { rows } = (await client.executeRaw("SELECT id FROM entries"))[0];
        return { before, count, aborted, rows };
      } finally {
        stop();
      }
    } finally {
      client.close();
      writer.close();
      db.close();
    }
  });
  expect(result).toEqual({
    before: 0,
    count: 2,
    aborted: true,
    rows: [[{ type: "integer", value: "4" }]],
  });
});

test("offline tabs reread the same store after a commit or a missed wakeup", async ({
  page,
  context,
}) => {
  const url = process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html";
  await page.goto(url);
  await page.waitForFunction(() => "sql" in window);
  const writer = await context.newPage();
  try {
    await writer.goto(url);
    await writer.waitForFunction(() => "sql" in window);
    const notices: unknown[] = [];
    await writer.exposeFunction("recordCommitNotice", (value: unknown) => notices.push(value));
    await writer.evaluate(() => {
      const record = (
        window as Window & { recordCommitNotice: (value: unknown) => Promise<number> }
      ).recordCommitNotice;
      const post = BroadcastChannel.prototype.postMessage;
      BroadcastChannel.prototype.postMessage = function (value: unknown) {
        void record(value);
        post.call(this, value);
      };
    });
    const write = (name: string, sql: string, rollback = false, silent = false) =>
      writer.evaluate(
        async ({ name, sql, rollback, silent }) => {
          if (silent) BroadcastChannel.prototype.postMessage = () => {};
          const db = await window.sql.Database.open(name);
          const client = db.client();
          try {
            if (!rollback) await client.executeRaw(sql);
            else {
              const tx = await client.transaction();
              try {
                await tx.executeRaw(sql);
                await tx.rollback();
              } finally {
                tx.close();
              }
            }
          } finally {
            client.close();
            db.close();
          }
        },
        { name, sql, rollback, silent }
      );

    await write("shared", "CREATE TABLE entries (id INTEGER PRIMARY KEY)");
    await page.evaluate(async () => {
      const db = await window.sql.Database.open("shared");
      const client = db.client();
      const stop = db.onCommit(async () => {
        const [{ rows }] = await client.executeRaw("SELECT id FROM entries ORDER BY id");
        document.body.dataset.entries = JSON.stringify(rows);
      });
      window.addEventListener(
        "test:dispose",
        () => {
          stop();
          client.close();
          db.close();
        },
        { once: true }
      );
    });

    await context.setOffline(true);
    await write("other", "CREATE TABLE unrelated (id INTEGER PRIMARY KEY)");
    await write("shared", "INSERT INTO entries VALUES (9)", true);
    await write("shared", "DELETE FROM entries WHERE id = 9");
    await page.evaluate(() => window.dispatchEvent(new Event("pageshow")));
    expect(await page.locator("body").getAttribute("data-entries")).toBeNull();
    await write("shared", "INSERT INTO entries VALUES (1)");
    await expect(page.locator("body")).toHaveAttribute("data-entries", /"value":"1"/);
    await expect.poll(() => notices.length).toBeGreaterThan(0);
    expect(notices.every((notice) => notice === null)).toBe(true);

    await write("shared", "INSERT INTO entries VALUES (2)", false, true);
    await page.bringToFront();
    await page.evaluate(() => window.dispatchEvent(new Event("pageshow")));
    await expect(page.locator("body")).toHaveAttribute("data-entries", /"value":"2"/);
  } finally {
    await page.evaluate(() => window.dispatchEvent(new Event("test:dispose")));
    await writer.close();
    await context.setOffline(false);
  }
});

test("local metadata writes keep onCommit, BroadcastChannel, and logical_revision silent", async ({
  page,
}) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
  const result = await page.evaluate(async () => {
    const readMeta = async (name: string) => {
      const idb = await new Promise<IDBDatabase>((resolve, reject) => {
        const req = indexedDB.open(`ofdb:sql:${name}`);
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
      try {
        return await new Promise<{ revision: string; logical: string | undefined }>(
          (resolve, reject) => {
            const tx = idb.transaction("meta", "readonly");
            const meta = tx.objectStore("meta");
            const rev = meta.get("revision");
            const logical = meta.get("logical_revision");
            tx.oncomplete = () => resolve({ revision: rev.result, logical: logical.result });
            tx.onabort = () => reject(tx.error);
          }
        );
      } finally {
        idb.close();
      }
    };

    const db = await window.sql.Database.open("meta-silent");
    const client = db.client();
    let count = 0;
    let notices = 0;
    const origPost = BroadcastChannel.prototype.postMessage;
    BroadcastChannel.prototype.postMessage = function (value: unknown) {
      notices++;
      origPost.call(this, value);
    };
    try {
      await client.executeRaw(
        "CREATE TABLE items (id UUID PRIMARY KEY, label TEXT); INSERT INTO items (label) VALUES ('seed')"
      );
      const before = await readMeta("meta-silent");
      const stop = db.onCommit(() => {
        count++;
      });
      try {
        await db.checkForCommits();
        notices = 0;
        const saved = await db.replaceInitialRestoreTag(
          undefined,
          Uint8Array.of(1, 2, 3),
          () => true
        );
        await db.checkForCommits();
        window.dispatchEvent(new Event("pageshow"));
        await db.checkForCommits();
        const after = await readMeta("meta-silent");
        const wasm = await window.sqlWasm.SqlDatabase.open("meta-silent");
        let wasmRev: string;
        try {
          wasmRev = (await wasm.commit_revision()).toString();
        } finally {
          wasm.free();
        }
        return { saved, count, notices, before, after, wasmRev };
      } finally {
        stop();
      }
    } finally {
      BroadcastChannel.prototype.postMessage = origPost;
      client.close();
      db.close();
    }
  });
  expect(result.saved).toBe(true);
  expect(result.count).toBe(0);
  expect(result.notices).toBe(0);
  expect(BigInt(result.after.revision)).toBe(BigInt(result.before.revision) + 1n);
  expect(result.after.logical).toBe(result.before.logical);
  expect(result.wasmRev).toBe(result.before.logical);
});

test("onCommit fires for LocalClient and RemoteSync commits, not repeat no-op sync", async ({
  page,
}) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
  const result = await page.evaluate(async () => {
    function transportPair() {
      interface Endpoint {
        queue: Uint8Array[];
        waiting: ((data: Uint8Array) => void) | undefined;
        peer: Endpoint | undefined;
      }
      const endpoints: Endpoint[] = [0, 1].map(() => ({
        queue: [],
        waiting: undefined,
        peer: undefined,
      }));
      endpoints[0].peer = endpoints[1];
      endpoints[1].peer = endpoints[0];
      return endpoints.map((endpoint) => ({
        canApply: () => true,
        send(data: Uint8Array) {
          const peer = endpoint.peer;
          if (!peer) return Promise.reject(new Error("missing peer"));
          const copy = new Uint8Array(data);
          if (peer.waiting) {
            peer.waiting(copy);
            peer.waiting = undefined;
          } else {
            peer.queue.push(copy);
          }
          return Promise.resolve();
        },
        receive() {
          const data = endpoint.queue.shift();
          if (data) return Promise.resolve(data);
          return new Promise<Uint8Array>((resolve) => {
            endpoint.waiting = resolve;
          });
        },
      }));
    }

    const a = await window.sql.Database.open("origin-a");
    const b = await window.sql.Database.open("origin-b");
    const aClient = a.client();
    const bClient = b.client();
    let count = 0;
    let notify: (() => void) | undefined;
    const next = () =>
      new Promise<void>((resolve) => {
        notify = resolve;
      });
    const sync = async () => {
      const [ta, tb] = transportPair();
      await Promise.all([
        a.synchronizeHistory(ta, "initiator"),
        b.synchronizeHistory(tb, "responder"),
      ]);
    };
    try {
      await aClient.executeRaw(
        "CREATE TABLE entries (id INTEGER PRIMARY KEY, value TEXT); INSERT INTO entries VALUES (1, 'v0')"
      );
      await sync();
      const stop = b.onCommit(() => {
        count++;
        notify?.();
      });
      try {
        await b.checkForCommits();
        await aClient.executeRaw("UPDATE entries SET value = 'from-a' WHERE id = 1");
        const remote = next();
        await sync();
        await remote;
        const afterRemote = count;

        await sync();
        await b.checkForCommits();
        const afterNoop = count;

        const local = next();
        await bClient.executeRaw("UPDATE entries SET value = 'from-b' WHERE id = 1");
        await local;
        const afterLocal = count;
        return { afterRemote, afterNoop, afterLocal };
      } finally {
        stop();
      }
    } finally {
      aClient.close();
      bClient.close();
      a.close();
      b.close();
    }
  });
  expect(result).toEqual({
    afterRemote: 1,
    afterNoop: 1,
    afterLocal: 2,
  });
});

test("inserting 100 rows on a 3-index table in one transaction fires onCommit once", async ({
  page,
}) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
  const result = await page.evaluate(async () => {
    const readLogical = async (name: string) => {
      const idb = await new Promise<IDBDatabase>((resolve, reject) => {
        const req = indexedDB.open(`ofdb:sql:${name}`);
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error);
      });
      try {
        return await new Promise<string | undefined>((resolve, reject) => {
          const tx = idb.transaction("meta", "readonly");
          const req = tx.objectStore("meta").get("logical_revision");
          tx.oncomplete = () => resolve(req.result);
          tx.onabort = () => reject(tx.error);
        });
      } finally {
        idb.close();
      }
    };

    const db = await window.sql.Database.open("indexed-100");
    const client = db.client();
    let count = 0;
    let notify: (() => void) | undefined;
    try {
      await client.executeRaw(
        "CREATE TABLE items (id UUID PRIMARY KEY, code TEXT, g1 TEXT, g2 TEXT); \
         CREATE UNIQUE INDEX idx_code ON items (code); \
         CREATE INDEX idx_g1 ON items (g1); \
         CREATE INDEX idx_g2 ON items (g2)"
      );
      const before = await readLogical("indexed-100");
      const stop = db.onCommit(() => {
        count++;
        notify?.();
      });
      try {
        await db.checkForCommits();
        const done = new Promise<void>((resolve) => {
          notify = resolve;
        });
        const values = Array.from(
          { length: 100 },
          (_, i) => `('code-${String(i).padStart(3, "0")}', 'a-${i % 5}', 'b-${i % 7}')`
        ).join(", ");
        await client.executeRaw(`INSERT INTO items (code, g1, g2) VALUES ${values}`);
        await done;
        await db.checkForCommits();
        const after = await readLogical("indexed-100");
        return { count, before, after };
      } finally {
        stop();
      }
    } finally {
      client.close();
      db.close();
    }
  });
  expect(result.count).toBe(1);
  expect(BigInt(result.after ?? "0")).toBe(BigInt(result.before ?? "0") + 1n);
});
