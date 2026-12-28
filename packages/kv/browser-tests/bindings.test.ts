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
      await client.set("flag", "initial");
      (await subscription.nextEvent())?.free();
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

  expect(result.observedPeerCommit).toBe(true);
  expect(result.includesBlob).toBe(false);
  expect(result.noRejectedEvent).toBe(true);
  expect(result.commitError).toBe("rejected");
  expect(result.retained).toEqual([{ key: "flag", value: "durable" }]);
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
    try {
      const wait = subscription.waitForChanges();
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
        return { busy, cancelled, closed, woke, gotEvent };
      } finally {
        next.close();
      }
    } finally {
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
  });
});

test("another tab's writes are readable without a local notification", async ({
  page,
  context,
}, testInfo) => {
  const entry = testInfo.project.metadata.entry as string;
  const writer = await context.newPage();
  try {
    await writer.goto("/package.json");
    await page.evaluate(async (entry) => {
      const { Database } = (await import(entry)) as typeof import("../src/index.js");
      const database = await Database.open("cross-tab");
      const client = database.client();
      const subscription = database.syncChanges();
      const read = async () => {
        try {
          const value = await client.get("external");
          const event = await subscription.nextEvent();
          const notified = event !== undefined;
          event?.free();
          return { value, notified };
        } finally {
          subscription.close();
          client.close();
          database.close();
        }
      };
      Object.assign(window, { read });
    }, entry);
    await writer.evaluate(async (entry) => {
      const { Database } = (await import(entry)) as typeof import("../src/index.js");
      const database = await Database.open("cross-tab");
      const client = database.client();
      try {
        await client.set("external", true);
      } finally {
        client.close();
        database.close();
      }
    }, entry);
    const result = await page.evaluate(() =>
      (window as unknown as { read(): Promise<unknown> }).read()
    );
    expect(result).toEqual({ value: true, notified: false });
  } finally {
    await writer.close();
  }
});
