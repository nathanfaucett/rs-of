import { expect, test } from "./test.js";

test("validated direct publication survives loss of its receipt and reopen", async ({
  page,
  context,
}) => {
  test.setTimeout(60_000);
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
  const outcome = page.evaluate(async () => {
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
      let finishing = false;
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
                if (!i && text === '["done"]') finishing = true;
                if (!i && mode === "other-peer" && text.startsWith('["resolve",')) {
                  throw Error("Another destination must not resolve B’s publication");
                }
                if (!i && text.startsWith('["publish",')) {
                  publishing = true;
                  if (mode === "source-race") {
                    await new Promise<void>((resolve) => {
                      window.addEventListener("resume-compare", () => resolve(), { once: true });
                      document.body.dataset.compare = "paused";
                    });
                  }
                }
                if (i && publishing && mode === "drop" && text === '["ok"]')
                  throw Error("lost receipt");
                if (i && text === '["ok",true]') resolved = true;
                // Ordered delivery, independent of whether the other side is currently reading.
                void writer.write(frame.slice()).catch(() => abort.abort());
              },
              async receive() {
                const { value } = await reader.read();
                if (!value) throw Error("closed");
                if (!i && finishing && mode === "close-after-ack") abort.abort();
                return value;
              },
            },
            {
              scope: i && mode === "mismatch" ? "wrong" : "slot",
              peerKey: i ? "A" : mode === "other-peer" ? "C" : "B",
              records,
              async validate(stage) {
                if (i && mode === "stale")
                  await sql(b, "INSERT INTO items VALUES ('race','committed')");
                if (i && mode === "mutate-stage")
                  await sql(stage, "INSERT INTO items VALUES ('unapproved','not-published')");
                if (mode === "deny") throw Error("invalid stage");
                await sql(stage, "SELECT id, cipher FROM items");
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
      const sourceRace = await run("source-race");
      const afterSourceRace = (await sql(b, "SELECT id FROM items"))[0].rows.length;
      const changedStage = await run("mutate-stage");
      const afterChangedStage = (await sql(b, "SELECT id FROM items"))[0].rows.length;
      const stale = await run("stale");
      const afterRace = (await sql(b, "SELECT id FROM items"))[0].rows.length;
      const lost = await run("drop");
      a.close();
      b.close();
      a = await Database.open("direct-a");
      b = await Database.open("direct-b");
      const other = await Database.open("direct-c");
      const savedB = b;
      b = other;
      const thirdPeer = await run("other-peer");
      b.close();
      b = savedB;
      const retry = await run("close-after-ack");
      return {
        mismatch: mismatch.every((x) => x !== "ok"),
        denied: denied.every((x) => x !== "ok"),
        untouched,
        restore,
        pinnedCount,
        sourceRace: sourceRace[0],
        afterSourceRace,
        changedStage: changedStage.every((x) => x !== "ok"),
        afterChangedStage,
        stale: stale.every((x) => x !== "ok"),
        afterRace,
        lost: lost.every((x) => x !== "ok"),
        thirdPeer,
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
  void outcome.catch(() => {});
  const writer = await context.newPage();
  try {
    await expect(page.locator("body")).toHaveAttribute("data-compare", "paused", {
      timeout: 30_000,
    });
    await writer.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
    await writer.waitForFunction(() => "sql" in window);
    await writer.evaluate(async () => {
      const database = await window.sql.Database.open("direct-a");
      const client = database.client();
      try {
        await client.executeRaw("INSERT INTO items VALUES ('local-race','committed')");
      } finally {
        client.close();
        database.close();
      }
    });
  } finally {
    await page.evaluate(() => window.dispatchEvent(new Event("resume-compare")));
    await writer.close();
  }
  await expect(outcome).resolves.toEqual({
    mismatch: true,
    denied: true,
    untouched: true,
    restore: ["ok", "ok"],
    lost: true,
    thirdPeer: ["ok", "ok"],
    retry: ["ok", "ok"],
    resolved: true,
    count: 6,
    pinnedCount: 1,
    sourceRace: expect.stringContaining("Local history changed before publication"),
    afterSourceRace: 3,
    changedStage: true,
    afterChangedStage: 3,
    stale: true,
    afterRace: 4,
    equal: true,
  });
});
