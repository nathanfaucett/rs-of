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
