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
    const { Database } = (await import(entry)) as typeof import("../src/index.js");
    const database = await Database.open("kv-commits");
    const client = database.client();
    const staleDatabase = await Database.open("kv-commits");
    const staleClient = staleDatabase.client();
    const subscription = staleDatabase.syncChanges();
    try {
      await client.set("flag", "initial");
      const staleTransaction = await staleClient.transaction();
      await staleTransaction.set("flag", "rejected");
      await client.set("flag", "durable");
      const commitRejected = await staleTransaction.commit().then(
        () => false,
        () => true
      );
      const noRejectedEvent = (await subscription.nextEvent()) === undefined;
      await staleClient.set("flag", "accepted");
      const acceptedEvent = await subscription.nextEvent();
      const acceptedValue = await staleClient.get("flag");
      await staleClient.set("flag", "latest");
      const laterEvent = await subscription.nextEvent();
      const laterValue = await staleClient.get("flag");
      const acceptedBytes = Array.from(acceptedEvent?.blob ?? []);
      const laterBytes = Array.from(laterEvent?.blob ?? []);
      acceptedEvent?.free();
      laterEvent?.free();
      return {
        commitRejected,
        noRejectedEvent,
        acceptedValue,
        laterValue,
        acceptedBytes,
        laterBytes,
      };
    } finally {
      subscription.close();
      staleClient.close();
      client.close();
      staleDatabase.close();
      database.close();
    }
  }, testInfo.project.metadata.entry as string);

  expect(result.noRejectedEvent).toBe(true);
  expect(result.commitRejected).toBe(true);
  expect(result.acceptedValue).toBe("accepted");
  expect(result.laterValue).toBe("latest");
  expect(result.laterBytes).not.toEqual(result.acceptedBytes);
  expect(result.acceptedBytes.length).toBeGreaterThan(0);
  expect(result.laterBytes.length).toBeGreaterThan(0);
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
