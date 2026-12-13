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
    const wasm = (await import(entry)) as typeof import("../pkg/ofdb_kv_wasm.js");
    await wasm.default();
    const database = await wasm.KvDatabase.open("kv-commits");
    const client = database.client();
    const staleDatabase = await wasm.KvDatabase.open("kv-commits");
    const staleClient = staleDatabase.client();
    const subscription = staleDatabase.sync_changes();
    try {
      await client.set("flag", JSON.stringify("initial"));
      const staleTransaction = await staleClient.transaction();
      await staleTransaction.set("flag", JSON.stringify("rejected"));
      await client.set("flag", JSON.stringify("durable"));
      let commitRejected = false;
      try {
        await staleTransaction.commit();
      } catch {
        commitRejected = true;
      }

      const noRejectedEvent = (await subscription.next_event()) === undefined;
      await staleClient.set("flag", JSON.stringify("accepted"));
      const acceptedEvent = await subscription.next_event();
      const acceptedValue = await staleClient.get("flag");
      await staleClient.set("flag", JSON.stringify("latest"));
      const laterEvent = await subscription.next_event();
      const laterValue = await staleClient.get("flag");
      return {
        commitRejected,
        noRejectedEvent,
        acceptedValue,
        laterValue,
        acceptedBytes: Array.from(acceptedEvent?.blob ?? []),
        laterBytes: Array.from(laterEvent?.blob ?? []),
      };
    } finally {
      subscription.free();
      staleClient.free();
      client.free();
      staleDatabase.free();
      database.free();
    }
  }, `${testInfo.project.metadata.root}/pkg/ofdb_kv_wasm.js`);

  expect(result.noRejectedEvent).toBe(true);
  expect(result.commitRejected).toBe(true);
  expect(result.acceptedValue).toBe(JSON.stringify("accepted"));
  expect(result.laterValue).toBe(JSON.stringify("latest"));
  expect(result.laterBytes).not.toEqual(result.acceptedBytes);
  expect(result.acceptedBytes.length).toBeGreaterThan(0);
  expect(result.laterBytes.length).toBeGreaterThan(0);
});
