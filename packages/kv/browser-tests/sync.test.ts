import { expect, test } from "@playwright/test";
import type { SyncTransport } from "../src/index.js";

test.beforeEach(async ({ page }) => {
  await page.goto("/package.json");
});

test("exchanges offline writes, tombstones and recreated keys between replicas", async ({
  page,
}, testInfo) => {
  const entry = testInfo.project.metadata.entry as string;
  const result = await page.evaluate(async (entry) => {
    const { Database } = (await import(entry)) as typeof import("../src/index.js");
    const left = await Database.open("left");
    const right = await Database.open("right");
    const a = left.client();
    const b = right.client();

    function transport(port: MessagePort): SyncTransport {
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
        canApply: () => true,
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
          left.synchronizeHistory(transport(port1), "initiator"),
          right.synchronizeHistory(transport(port2), "responder"),
        ]);
      } finally {
        port1.close();
        port2.close();
      }
    }

    await a.set("left-only", "one");
    await a.set("recreated", "old generation");
    await b.set("right-only", "two");
    let failed: string | undefined;
    try {
      await left.synchronizeHistory(
        {
          canApply: () => true,
          async send() {
            throw new Error("connection closed");
          },
          async receive() {
            throw new Error("connection closed");
          },
        },
        "initiator"
      );
    } catch (error) {
      failed = String(error);
    }
    await exchange();
    const initial = [await b.get("left-only"), await a.get("right-only")];

    await a.delete("left-only");
    await a.delete("recreated");
    await a.set("recreated", "new generation");
    await b.set("recreated", "offline edit to old generation");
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
          recreated: await client.get("recreated"),
        };
      })
    );
  }, entry);
  expect(persisted).toEqual([
    { deleted: true, current: "edited", recreated: "new generation" },
    { deleted: true, current: "edited", recreated: "new generation" },
  ]);
});

test("cancellation prevents transport use and oversized frames are rejected", async ({
  page,
}, testInfo) => {
  const entry = testInfo.project.metadata.entry as string;
  const result = await page.evaluate(async (entry) => {
    const { Database, Error: KvError } = (await import(entry)) as typeof import("../src/index.js");
    const database = await Database.open("checked");
    let calls = 0;
    let frame: unknown = new Uint8Array(1024 * 1024 + 1);
    const transport = {
      async send() {
        calls++;
      },
      async receive() {
        calls++;
        return frame;
      },
    };
    async function failure(canApply?: () => boolean) {
      try {
        await Reflect.apply(database.synchronizeHistory, database, [
          { ...transport, canApply },
          "responder",
        ]);
        return { message: "unexpected success", kind: null };
      } catch (error) {
        return { message: String(error), kind: error instanceof KvError ? error.kind : null };
      }
    }
    const omitted = await failure();
    const cancelled = await failure(() => false);
    const callsWhileCancelled = calls;
    const oversized = await failure(() => true);
    frame = new Uint16Array(1);
    const malformed = await failure(() => true);
    return {
      malformed,
      omitted,
      cancelled,
      callsWhileCancelled,
      oversized,
      rows: await database.client().scanAll(),
    };
  }, entry);
  expect(result.omitted.message).toContain("canApply callback is required");
  expect(result.cancelled.message).toContain("KV synchronization cancelled");
  expect(result.callsWhileCancelled).toBe(0);
  expect(result.oversized.message).toContain("KV history frame exceeds");
  expect(result.oversized.kind).toBe("limit-exceeded");
  expect(result.malformed.kind).toBe("protocol");
  expect(result.rows).toEqual([]);
});

test("restores a snapshot larger than one frame through IndexedDB", async ({ page }, testInfo) => {
  const entry = testInfo.project.metadata.entry as string;
  const result = await page.evaluate(async (entry) => {
    const { Database } = (await import(entry)) as typeof import("../src/index.js");
    const source = await Database.open("large-source");
    const target = await Database.open("large-target");
    const value = "!" + "v".repeat(1_200_000);
    await source.client().set("snapshot", value);
    const { port1, port2 } = new MessageChannel();
    const frameLengths: number[] = [];
    function transport(port: MessagePort): SyncTransport {
      const queued: Uint8Array[] = [];
      let waiting: ((frame: Uint8Array) => void) | undefined;
      port.onmessage = ({ data }) => {
        const resolve = waiting;
        waiting = undefined;
        if (resolve) resolve(data);
        else queued.push(data);
      };
      return {
        canApply: () => true,
        async send(frame) {
          frameLengths.push(frame.byteLength);
          port.postMessage(frame);
        },
        async receive() {
          return (
            queued.shift() ??
            new Promise((resolve) => {
              waiting = resolve;
            })
          );
        },
      };
    }
    try {
      await Promise.all([
        source.synchronizeHistory(transport(port1), "initiator"),
        target.synchronizeHistory(transport(port2), "responder"),
      ]);
      return {
        matches: (await target.client().get("snapshot")) === value,
        maxFrame: Math.max(...frameLengths),
      };
    } finally {
      port1.close();
      port2.close();
    }
  }, entry);
  expect(result).toEqual({ matches: true, maxFrame: 1024 * 1024 });
});
