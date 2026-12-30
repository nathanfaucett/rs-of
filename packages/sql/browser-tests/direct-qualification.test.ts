import type { Page } from "@playwright/test";
import { expect, test } from "./test.js";

test.beforeEach(async ({ page }) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
  await installDirectSync(page);
});

type Records = {
  table: string;
  identity: string;
  envelope: string[];
  resolveBy?: string[];
}[];
type Replica = Awaited<ReturnType<typeof window.sql.Database.open>>;

declare global {
  interface Window {
    /** One direct replica round over in-memory frames. `initiator` pulls and publishes. */
    directSync(initiator: Replica, responder: Replica, records: Records): Promise<void>;
    run(database: Replica, sql: string): Promise<unknown[][]>;
  }
}

async function installDirectSync(page: Page) {
  await page.evaluate(() => {
    window.run = async (database, sql) => {
      const client = database.client();
      try {
        const results = await client.executeRaw(sql);
        return results.at(-1)?.rows.map((row) => row.map((cell) => cell.value)) ?? [];
      } finally {
        client.close();
      }
    };
    window.directSync = async (initiator, responder, records) => {
      const abort = new AbortController();
      const pipes = [new TransformStream<Uint8Array>(), new TransformStream<Uint8Array>()] as const;
      const results = await Promise.allSettled(
        [initiator, responder].map(async (database, side) => {
          const writer = pipes[side === 0 ? 0 : 1].writable.getWriter();
          const reader = pipes[side === 0 ? 1 : 0].readable.getReader();
          abort.signal.addEventListener("abort", () => void reader.cancel().catch(() => {}));
          await database.syncDirectReplica(
            {
              role: side === 0 ? "initiator" : "responder",
              closed: abort.signal,
              close: () => abort.abort(),
              canApply: () => !abort.signal.aborted,
              async send(frame) {
                void writer.write(frame.slice()).catch(() => abort.abort());
              },
              async receive() {
                const { value } = await reader.read();
                if (!value) throw Error("closed");
                return value;
              },
            },
            {
              scope: "slot",
              peerKey: side === 0 ? "responder" : "initiator",
              records,
              validate: async () => {},
            }
          );
        })
      );
      const failed = results.find((result) => result.status === "rejected");
      if (failed) throw failed.reason;
    };
  });
}

test("a replica behind by a migration upgrades from its direct peer", async ({ page }) => {
  const outcome = await page.evaluate(async () => {
    const { Database } = window.sql;
    const records = [
      { table: "items", identity: "id", envelope: ["body"] },
      {
        table: "_ofdb_migrations",
        identity: "id",
        envelope: ["version", "description", "fingerprint", "execution_time"],
      },
    ];
    const first = {
      version: 1,
      description: "items",
      sql: "CREATE TABLE items (id TEXT PRIMARY KEY, body TEXT)",
    };
    const second = {
      version: 2,
      description: "notes",
      sql: "ALTER TABLE items ADD COLUMN note TEXT",
    };
    const behind = await Database.open("rolling-behind");
    const ahead = await Database.open("rolling-ahead");
    const migrate = async (database: Replica, plan: (typeof first)[]) => {
      const client = database.client();
      try {
        await client.migrate(plan);
      } finally {
        client.close();
      }
    };
    try {
      await migrate(ahead, [first]);
      await window.run(ahead, "INSERT INTO items VALUES ('shared', 'base')");
      await window.directSync(behind, ahead, records);
      await migrate(ahead, [first, second]);
      await window.run(ahead, "UPDATE items SET note = 'upgraded' WHERE id = 'shared'");
      await window.run(behind, "INSERT INTO items VALUES ('offline', 'kept')");
      await window.directSync(behind, ahead, records);
      // The upgraded ledger satisfies the newer application plan without reapplying it.
      await migrate(behind, [first, second]);
      const query = "SELECT id, body, note FROM items ORDER BY id";
      return { behind: await window.run(behind, query), ahead: await window.run(ahead, query) };
    } finally {
      behind.close();
      ahead.close();
    }
  });
  const rows = [
    ["offline", "kept", undefined],
    ["shared", "base", "upgraded"],
  ];
  expect(outcome).toEqual({ behind: rows, ahead: rows });
});

test("direct sync never publishes a split encrypted envelope", async ({ page }) => {
  const outcome = await page.evaluate(async () => {
    const { Database } = window.sql;
    const records = [
      {
        table: "items",
        identity: "id",
        envelope: ["cipher", "nonce"],
        resolveBy: ["cipher", "nonce"],
      },
    ];
    const left = await Database.open("envelope-left");
    const right = await Database.open("envelope-right");
    const query = "SELECT cipher, nonce FROM items WHERE id = 'one'";
    try {
      await window.run(left, "CREATE TABLE items (id TEXT PRIMARY KEY, cipher TEXT, nonce TEXT)");
      await window.run(left, "INSERT INTO items VALUES ('one', 'cipher-base', 'nonce-base')");
      await window.directSync(right, left, records);

      await window.run(left, "UPDATE items SET cipher = 'cipher-left', nonce = 'nonce-left'");
      await window.run(right, "UPDATE items SET cipher = 'cipher-right', nonce = 'nonce-right'");
      await window.directSync(right, left, records);
      const whole = [await window.run(left, query), await window.run(right, query)];

      await window.run(left, "UPDATE items SET cipher = 'cipher-only'");
      await window.run(right, "UPDATE items SET nonce = 'nonce-only'");
      const refused = await window.directSync(right, left, records).then(
        () => false,
        () => true
      );
      const after = [await window.run(left, query), await window.run(right, query)];
      return { whole, refused, after };
    } finally {
      left.close();
      right.close();
    }
  });
  const [left, right] = outcome.whole;
  expect(left).toEqual(right);
  // Both fields come from one writer.
  expect([[["cipher-left", "nonce-left"]], [["cipher-right", "nonce-right"]]]).toContainEqual(left);
  // A one-sided write either keeps each source envelope whole, or is refused.
  if (outcome.refused) {
    expect(outcome.after[0]?.[0]?.[0]).toBe("cipher-only");
    expect(outcome.after[1]?.[0]?.[1]).toBe("nonce-only");
  } else {
    expect(outcome.after[0]).toEqual(outcome.after[1]);
    expect(outcome.after[0]).not.toEqual([["cipher-only", "nonce-only"]]);
  }
});

test("a browser replica above one session budget converges over direct sync", async ({ page }) => {
  test.setTimeout(900_000);
  const outcome = await page.evaluate(async () => {
    const { Database } = window.sql;
    const records = [{ table: "items", identity: "id", envelope: ["body"] }];
    const source = await Database.open("large-source");
    const target = await Database.open("large-target");
    const count = async (database: Replica) =>
      Number((await window.run(database, "SELECT COUNT(*) FROM items"))[0]?.[0]);
    const revisions = async () => [
      String(await source.historyRevision()),
      String(await target.historyRevision()),
    ];
    try {
      await window.run(source, "CREATE TABLE items (id TEXT PRIMARY KEY, body BLOB)");
      const client = source.client();
      const transaction = await client.transaction();
      // 70 MiB of random bytes: above one session's 64 MiB budget, and incompressible.
      for (let row = 0; row < 560; row++) {
        const body = new Uint8Array(128 * 1024);
        for (let offset = 0; offset < body.length; offset += 65_536)
          crypto.getRandomValues(body.subarray(offset, offset + 65_536));
        const hex = Array.from(body, (byte) => byte.toString(16).padStart(2, "0")).join("");
        await transaction.executeRaw(`INSERT INTO items VALUES ('${row}', X'${hex}')`);
      }
      await transaction.commit();
      transaction.close();
      client.close();
      // The initiator restores by paged pulls.
      await window.directSync(target, source, records);
      const restored = { rows: await count(target), revisions: await revisions() };
      // An initiator with the rows publishes them to an empty peer in parts.
      const empty = await Database.open("large-empty");
      await window.directSync(target, empty, records);
      const uploaded = {
        rows: await count(empty),
        same: String(await empty.historyRevision()) === String(await target.historyRevision()),
      };
      empty.close();
      return { restored, uploaded };
    } finally {
      source.close();
      target.close();
    }
  });
  expect(outcome.restored.rows).toBe(560);
  expect(outcome.restored.revisions[0]).toBe(outcome.restored.revisions[1]);
  expect(outcome.uploaded).toEqual({ rows: 560, same: true });
});
