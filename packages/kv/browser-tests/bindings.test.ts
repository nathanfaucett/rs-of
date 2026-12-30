import { expect, test } from "@playwright/test";

test.beforeEach(async ({ page }) => {
  await page.goto("/package.json");
});

test("generated module exports KV bindings without SQL", async ({ page }, testInfo) => {
  const exports = await page.evaluate(
    async (entry) => Object.keys(await import(entry)),
    `${testInfo.project.metadata.root}/pkg/ofdb_kv_wasm.js`
  );
  expect(exports).toEqual(
    expect.arrayContaining([
      "KvDatabase",
      "KvClient",
      "KvTransaction",
      "KvSyncRole",
      "KvChangeSubscription",
      "JsChangeEvent",
    ])
  );
  expect(exports.filter((name) => /sql/i.test(name))).toEqual([]);
});

test("KV committed changes exclude rejected writes", async ({ page }, testInfo) => {
  const result = await page.evaluate(async (entry) => {
    const { Database, Error: KvError } = (await import(entry)) as typeof import("../src/index.js");
    const database = await Database.open("kv-commits");
    const client = database.client();
    const staleDatabase = await Database.open("kv-commits");
    const staleClient = staleDatabase.client();
    const subscription = staleDatabase.syncChanges();
    try {
      await client.set("é/雪", "initial");
      const first = await subscription.nextEvent();
      const firstKey = first?.key;
      first?.free();
      const staleTransaction = await staleClient.transaction();
      await staleTransaction.set("flag", "rejected");
      await staleTransaction.set("uncommitted", true);
      await client.set("flag", "durable");
      const peerEvent = await subscription.nextEvent();
      const observedPeerCommit = peerEvent !== undefined;
      const includesBlob = peerEvent !== undefined && "blob" in peerEvent;
      peerEvent?.free();
      const commitError = await staleTransaction.commit().catch((error) => {
        if (!(error instanceof KvError)) throw error;
        return error.kind;
      });
      const reopened = await Database.open("kv-commits");
      const reader = reopened.client();
      let retained: Awaited<ReturnType<typeof reader.scanAll>>;
      try {
        retained = await reader.scanAll();
      } finally {
        reader.close();
        reopened.close();
      }
      const noRejectedEvent = (await subscription.nextEvent()) === undefined;
      await staleClient.set("flag", "accepted");
      const acceptedEvent = await subscription.nextEvent();
      const acceptedValue = await staleClient.get("flag");
      await staleClient.set("flag", "latest");
      const laterEvent = await subscription.nextEvent();
      const laterValue = await staleClient.get("flag");
      const notifiedAccepted = acceptedEvent !== undefined;
      const notifiedLater = laterEvent !== undefined;
      acceptedEvent?.free();
      laterEvent?.free();
      return {
        firstKey,
        commitError,
        retained,
        observedPeerCommit,
        includesBlob,
        noRejectedEvent,
        acceptedValue,
        laterValue,
        notifiedAccepted,
        notifiedLater,
      };
    } finally {
      subscription.close();
      staleClient.close();
      client.close();
      staleDatabase.close();
      database.close();
    }
  }, testInfo.project.metadata.entry as string);

  expect(result.firstKey).toBe("é/雪");
  expect(result.observedPeerCommit).toBe(true);
  expect(result.includesBlob).toBe(false);
  expect(result.noRejectedEvent).toBe(true);
  expect(result.commitError).toBe("rejected");
  expect(result.retained).toEqual([
    { key: "flag", value: "durable" },
    { key: "é/雪", value: "initial" },
  ]);
  expect(result.acceptedValue).toBe("accepted");
  expect(result.laterValue).toBe("latest");
  expect(result.notifiedAccepted).toBe(true);
  expect(result.notifiedLater).toBe(true);
});

test("closing an idle subscription settles its wait without a commit", async ({
  page,
}, testInfo) => {
  const result = await page.evaluate(async (entry) => {
    const { Database, Error: KvError } = (await import(entry)) as typeof import("../src/index.js");
    const db = await Database.open("idle-subscription");
    const client = db.client();
    const subscription = db.syncChanges();
    const nativeTimeout = window.setTimeout;
    const nativeInterval = window.setInterval;
    let timers = 0;
    window.setTimeout = (...args) => {
      timers++;
      return nativeTimeout(...args);
    };
    window.setInterval = (...args) => {
      timers++;
      return nativeInterval(...args);
    };
    try {
      const wait = subscription.waitForChanges();
      await new Promise<void>((resolve) => nativeTimeout(resolve, 30));
      const idleTimers = timers;
      const busy = await subscription
        .nextEvent()
        .catch((error) => (error instanceof KvError ? error.kind : String(error)));
      subscription.close();
      subscription.close();
      const cancelled = await wait;
      const closed = await subscription
        .nextEvent()
        .catch((error) => (error instanceof KvError ? error.kind : String(error)));
      const next = db.syncChanges();
      try {
        const wake = next.waitForChanges();
        await client.set("flag", true);
        const woke = await wake;
        const event = await next.nextEvent();
        const gotEvent = event !== undefined;
        event?.free();
        return { busy, cancelled, closed, woke, gotEvent, timers: idleTimers };
      } finally {
        next.close();
      }
    } finally {
      window.setTimeout = nativeTimeout;
      window.setInterval = nativeInterval;
      client.close();
      db.close();
    }
  }, testInfo.project.metadata.entry as string);
  expect(result).toEqual({
    busy: "rejected",
    cancelled: false,
    closed: "rejected",
    woke: true,
    gotEvent: true,
    timers: 0,
  });
});

for (const source of ["tab", "worker"] as const) {
  test(`another ${source} wakes a waiting reader after a durable commit`, async ({
    page,
    context,
  }, testInfo) => {
    const entry = testInfo.project.metadata.entry as string;
    await page.evaluate(async (entry) => {
      const { Database } = (await import(entry)) as typeof import("../src/index.js");
      const database = await Database.open("cross-context");
      const client = database.client();
      const subscription = database.syncChanges();
      const wake = subscription.waitForChanges();
      const read = async () => {
        try {
          const woke = await wake;
          const event = await subscription.nextEvent();
          const key = event?.key ?? null;
          event?.free();
          return { woke, key, value: await client.get("external") };
        } finally {
          subscription.close();
          client.close();
          database.close();
        }
      };
      Object.assign(window, { read });
    }, entry);

    if (source === "tab") {
      const writer = await context.newPage();
      try {
        await writer.goto("/package.json");
        await writer.evaluate(async (entry) => {
          const { Database } = (await import(entry)) as typeof import("../src/index.js");
          const database = await Database.open("cross-context");
          const client = database.client();
          try {
            const tx = await client.transaction();
            await tx.set("external", "discarded");
            await tx.rollback();
            await client.set("external", true);
          } finally {
            client.close();
            database.close();
          }
        }, entry);
      } finally {
        await writer.close();
      }
    } else {
      await page.evaluate(async (entry) => {
        const script = URL.createObjectURL(
          new Blob(
            [
              `
              import { Database } from ${JSON.stringify(new URL(entry, location.href).href)};
              try {
                const database = await Database.open("cross-context");
                const client = database.client();
                await client.set("external", true);
                client.close();
                database.close();
                postMessage("committed");
              } catch (error) {
                postMessage(String(error));
              }
            `,
            ],
            { type: "text/javascript" }
          )
        );
        const worker = new Worker(script, { type: "module" });
        try {
          await new Promise<void>((resolve, reject) => {
            worker.onmessage = ({ data }) => {
              if (data === "committed") resolve();
              else reject(new Error(data));
            };
            worker.onerror = (event) => reject(new Error(event.message));
          });
        } finally {
          worker.terminate();
          URL.revokeObjectURL(script);
        }
      }, entry);
    }
    const result = await page.evaluate(() =>
      (window as unknown as { read(): Promise<unknown> }).read()
    );
    expect(result).toEqual({ value: true, woke: true, key: null });
  });
}

test("KV reads complete while other writes commit", async ({ page }, testInfo) => {
  const result = await page.evaluate(async (entry) => {
    const { Database } = (await import(entry)) as typeof import("../src/index.js");
    const database = await Database.open("kv-concurrent-reads");
    const client = database.client();
    try {
      for (let index = 0; index < 64; index++) await client.set(`row/${index}`, index);
      const sizes: number[] = [];
      for (let round = 0; round < 20; round++) {
        const [rows, row] = await Promise.all([
          client.scanAll(),
          client.get("row/7"),
          client.set("other", round),
        ]);
        sizes.push(rows.filter(({ key }) => key.startsWith("row/")).length);
        if (row !== 7) throw new Error(`read ${String(row)}`);
      }
      return sizes;
    } finally {
      client.close();
      database.close();
    }
  }, testInfo.project.metadata.entry);
  expect(result).toEqual(Array(20).fill(64));
});
