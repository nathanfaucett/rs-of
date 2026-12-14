import { expect, test } from "@playwright/test";
import type { KvSyncTransport } from "../src/index.js";

test.beforeEach(async ({ page }) => {
  await page.goto("/package.json");
});

test("exchanges offline writes and deletions between IndexedDB replicas", async ({
  page,
}, testInfo) => {
  const entry = testInfo.project.metadata.entry as string;
  const result = await page.evaluate(async (entry) => {
    const { Database, KvSyncRole } = (await import(entry)) as typeof import("../src/index.js");
    const left = await Database.open("left");
    const right = await Database.open("right");
    const a = left.client();
    const b = right.client();

    function transport(port: MessagePort): KvSyncTransport {
      const queue: Uint8Array[] = [];
      let next: ((value: Uint8Array) => void) | undefined;
      port.onmessage = ({ data }) => {
        if (next) {
          const resolve = next;
          next = undefined;
          resolve(data);
        } else queue.push(data);
      };
      return {
        async send(frame) {
          port.postMessage(frame);
        },
        async receive() {
          return (
            queue.shift() ??
            new Promise((resolve) => {
              next = resolve;
            })
          );
        },
      };
    }

    async function exchange() {
      const { port1, port2 } = new MessageChannel();
      try {
        await Promise.all([
          left.synchronizeHistory(transport(port1), KvSyncRole.Initiator, () => true),
          right.synchronizeHistory(transport(port2), KvSyncRole.Responder, () => true),
        ]);
      } finally {
        port1.close();
        port2.close();
      }
    }

    await a.set("left-only", "one");
    await b.set("right-only", "two");
    let failed: string | undefined;
    try {
      await left.synchronizeHistory(
        {
          async send() {
            throw new Error("connection closed");
          },
          async receive() {
            throw new Error("connection closed");
          },
        },
        KvSyncRole.Initiator,
        () => true
      );
    } catch (error) {
      failed = String(error);
    }
    await exchange();
    const initial = [await b.get("left-only"), await a.get("right-only")];

    await a.delete("left-only");
    await b.set("right-only", "edited");
    await exchange();
    return { failed, initial };
  }, entry);

  expect(result.failed).toContain("connection closed");
  expect(result.initial).toEqual(["one", "two"]);
  await page.reload();
  const persisted = await page.evaluate(async (entry) => {
    const { Database } = (await import(entry)) as typeof import("../src/index.js");
    return Promise.all(
      ["left", "right"].map(async (name) => {
        const database = await Database.open(name);
        const client = database.client();
        return {
          deleted: (await client.get("left-only")) === undefined,
          current: await client.get("right-only"),
        };
      })
    );
  }, entry);
  expect(persisted).toEqual([
    { deleted: true, current: "edited" },
    { deleted: true, current: "edited" },
  ]);
});

test("cancellation prevents transport use and oversized frames are rejected", async ({
  page,
}, testInfo) => {
  const entry = testInfo.project.metadata.entry as string;
  const result = await page.evaluate(async (entry) => {
    const { Database, KvSyncRole } = (await import(entry)) as typeof import("../src/index.js");
    const database = await Database.open("checked");
    let calls = 0;
    const transport = {
      async send() {
        calls++;
      },
      async receive() {
        calls++;
        return new Uint8Array(8 * 1024 * 1024 + 1);
      },
    };
    async function failure(canSync?: () => boolean) {
      try {
        await Reflect.apply(database.synchronizeHistory, database, [
          transport,
          KvSyncRole.Responder,
          canSync,
        ]);
        return "unexpected success";
      } catch (error) {
        return String(error);
      }
    }
    const omitted = await failure();
    const cancelled = await failure(() => false);
    const callsWhileCancelled = calls;
    const oversized = await failure(() => true);
    return {
      omitted,
      cancelled,
      callsWhileCancelled,
      oversized,
      rows: await database.client().scanAll(),
    };
  }, entry);
  expect(result.omitted).toContain("canSync callback is required");
  expect(result.cancelled).toContain("KV synchronization cancelled");
  expect(result.callsWhileCancelled).toBe(0);
  expect(result.oversized).toContain("KV history frame exceeds");
  expect(result.rows).toEqual([]);
});
