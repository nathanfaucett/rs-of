import { expect, test } from "@playwright/test";
import type { Message } from "../src/index.js";

const entry = "/esm/index.js";

test.beforeEach(async ({ page }) => {
  await page.goto("/browser-tests/index.html");
});

test("a ready endpoint delivers a local mesh message", async ({ page }) => {
  const result = await page.evaluate(async (entry) => {
    const { Endpoint } = await import(entry);
    const endpoint = new Endpoint({ relayUrls: ["https://127.0.0.1:1"] });
    try {
      await endpoint.ready;
      const id = endpoint.id;
      const mesh = endpoint.mesh;
      const { promise, resolve } = Promise.withResolvers<Message>();
      const unsubscribe = mesh.onMessage(resolve);
      await mesh.send(id, new Uint8Array([42]));
      const message = await promise;
      unsubscribe();
      return {
        id,
        source: message.source,
        destination: message.destination,
        payload: [...message.payload],
      };
    } finally {
      await endpoint.close();
    }
  }, entry);
  expect(result).toEqual({
    id: expect.any(String),
    source: result.id,
    destination: result.id,
    payload: [42],
  });
});

test("close blocks endpoint calls and an existing mesh handle", async ({ page }) => {
  const errors = await page.evaluate(async (entry) => {
    const { Endpoint } = await import(entry);
    const endpoint = new Endpoint({ relayUrls: ["https://127.0.0.1:1"] });
    await endpoint.ready;
    const id = endpoint.id;
    const mesh = endpoint.mesh;
    await endpoint.close();
    return Promise.all([
      errorName(() => endpoint.mesh),
      errorName(() => endpoint.addPeer(id)),
      errorName(() => mesh.onMessage(() => {})),
      errorName(() => mesh.broadcast(new Uint8Array())),
    ]);

    async function errorName(operation: () => unknown): Promise<string | null> {
      try {
        await operation();
        return null;
      } catch (error) {
        return (error as Error).name;
      }
    }
  }, entry);
  expect(errors).toEqual(Array(4).fill("ClosedError"));
});

test("close during initialization prevents readiness", async ({ page }) => {
  const outcome = await page.evaluate(async (entry) => {
    const { Endpoint } = await import(entry);
    const endpoint = new Endpoint({ relayUrls: ["https://127.0.0.1:1"] });
    const closed = endpoint.close();
    const readiness = await endpoint.ready.then(
      () => "ready",
      (error: Error) => error.name
    );
    await closed;
    return readiness;
  }, entry);
  expect(outcome).toBe("ClosedError");
});

test("failed setup never exposes a usable mesh", async ({ page }) => {
  const outcome = await page.evaluate(async (entry) => {
    const { Endpoint } = await import(entry);
    const endpoint = new Endpoint({ relayUrls: ["https://127.0.0.1:1"] });
    endpoint.addPeer("invalid-peer-id");
    try {
      const rejected = await endpoint.ready.then(
        () => false,
        () => true
      );
      for (const operation of [
        () => endpoint.mesh,
        () => endpoint.id,
        () => endpoint.removePeer("invalid-peer-id"),
      ]) {
        try {
          operation();
          return "usable";
        } catch (error) {
          if ((error as Error).name !== "NotReadyError") throw error;
        }
      }
      return rejected ? "failed" : "ready";
    } finally {
      await endpoint.close();
    }
  }, entry);
  expect(outcome).toBe("failed");
});
