import { expect, test } from "./test.js";

test("validated direct publication survives loss of its receipt and reopen", async ({ page }) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
  const evidence = await page.evaluate(async () => {
    const { Database } = window.sql;
    let a = await Database.open("direct-a"),
      b = await Database.open("direct-b");
    const records = [{ table: "items", identity: "id", envelope: ["cipher"] }];
    const schema = "CREATE TABLE items (id TEXT PRIMARY KEY, cipher TEXT)";
    let resolved = false;
    async function run(mode = "normal") {
      const abort = new AbortController();
      const pipes = [new TransformStream<Uint8Array>(), new TransformStream<Uint8Array>()];
      let publishing = false;
      let pinned = false;
      const results = await Promise.allSettled(
        [a, b].map(async (db, i) => {
          const writer = pipes[i].writable.getWriter(),
            reader = pipes[1 - i].readable.getReader();
          abort.signal.addEventListener("abort", () => {
            void reader.cancel().catch(() => {});
          });
          await db.syncDirectReplica(
            {
              role: i ? "responder" : "initiator",
              closed: abort.signal,
              close: () => abort.abort(),
              canApply: () => !abort.signal.aborted,
              async send(frame) {
                const text = new TextDecoder().decode(frame);
                if (i && mode === "pin" && !pinned && text !== '["ok"]') {
                  pinned = true;
                  await sql(b, "INSERT INTO items VALUES ('later','concurrent')");
                }
                if (!i && text.startsWith('["publish",')) publishing = true;
                if (i && publishing && mode === "drop" && text === '["ok"]')
                  throw Error("lost receipt");
                if (i && text === '["ok",true]') resolved = true;
                // Ordered delivery, independent of whether the other side is currently reading.
                void writer.write(frame.slice()).catch(() => abort.abort());
              },
              async receive() {
                const { value } = await reader.read();
                if (!value) throw Error("closed");
                return value;
              },
            },
            {
              scope: i && mode === "mismatch" ? "wrong" : "slot",
              peerKey: i ? "A" : "B",
              records,
              async validate(stage) {
                if (i && mode === "stale")
                  await sql(b, "INSERT INTO items VALUES ('race','committed')");
                if (mode === "deny" || !(await stage.matchesSchema(schema)))
                  throw Error("invalid stage");
              },
            }
          );
        })
      );
      return results.map((r) => (r.status === "fulfilled" ? "ok" : String(r.reason)));
    }
    async function sql(db: typeof a, statement: string) {
      const c = db.client();
      try {
        return await c.executeRaw(statement);
      } finally {
        c.close();
      }
    }
    try {
      await sql(b, schema);
      await sql(b, "INSERT INTO items VALUES ('base','ciphertext')");
      const mismatch = await run("mismatch"),
        denied = await run("deny"),
        untouched = await a.initialRestoreIsEligible();
      const restore = await run("pin");
      const pinnedCount = (await sql(a, "SELECT id FROM items"))[0].rows.length;
      await sql(a, "INSERT INTO items VALUES ('a','left')");
      await sql(b, "INSERT INTO items VALUES ('b','right')");
      const stale = await run("stale");
      const afterRace = (await sql(b, "SELECT id FROM items"))[0].rows.length;
      const lost = await run("drop");
      a.close();
      b.close();
      a = await Database.open("direct-a");
      b = await Database.open("direct-b");
      const retry = await run();
      return {
        mismatch: mismatch.every((x) => x !== "ok"),
        denied: denied.every((x) => x !== "ok"),
        untouched,
        restore,
        pinnedCount,
        stale: stale.every((x) => x !== "ok"),
        afterRace,
        lost: lost.every((x) => x !== "ok"),
        retry,
        resolved,
        count: (await sql(a, "SELECT id FROM items"))[0].rows.length,
        equal: String(await a.historyRevision()) === String(await b.historyRevision()),
      };
    } finally {
      a.close();
      b.close();
    }
  });
  expect(evidence).toEqual({
    mismatch: true,
    denied: true,
    untouched: true,
    restore: ["ok", "ok"],
    lost: true,
    retry: ["ok", "ok"],
    resolved: true,
    count: 5,
    pinnedCount: 1,
    stale: true,
    afterRace: 4,
    equal: true,
  });
});
