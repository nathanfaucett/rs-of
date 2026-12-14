import { expect, test } from "./test.js";

test.beforeEach(async ({ page }) => {
  await page.goto(process.env.SQL_TEST_PAGE ?? "/browser-tests/index.html");
  await page.waitForFunction(() => "sql" in window);
});

test("close during deferred history receive defers the Rust free", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const wasm = window.sqlWasm;
    const originalFree = wasm.SqlDatabase.prototype.free;
    let freeCalls = 0;
    let closeError: string | undefined;
    try {
      wasm.SqlDatabase.prototype.free = function (this: InstanceType<typeof wasm.SqlDatabase>) {
        freeCalls++;
        return originalFree.call(this);
      };
      const { Database } = window.sql;
      const database = await Database.open("close-during-history");
      let started!: () => void;
      const receiveStarted = new Promise<void>((resolve) => {
        started = resolve;
      });
      let rejectReceive!: (error: Error) => void;
      let closed: boolean = false;
      let closeFailure: Error | undefined;
      const transport = {
        canApply: () => !closed,
        send: async () => undefined,
        receive: () => {
          started();
          if (closed) return Promise.reject(closeFailure);
          return new Promise<Uint8Array>((_, reject) => {
            rejectReceive = reject;
          });
        },
      };
      const operation = database.synchronizeHistory(transport);
      const settled = operation.then(
        () => "unexpected success",
        (error: unknown) => String(error)
      );
      await receiveStarted;
      try {
        database.close();
      } catch (error) {
        closeError = String(error);
      }
      const freeBeforeSettlement = freeCalls;
      closed = true;
      closeFailure = new Error("deferred-close");
      rejectReceive(closeFailure);
      const syncError = await settled;
      const freeAfterSettlement = freeCalls;
      database.close();
      const freeAfterSecondClose = freeCalls;
      return {
        closeError,
        syncError,
        freeBeforeSettlement,
        freeAfterSettlement,
        freeAfterSecondClose,
      };
    } finally {
      wasm.SqlDatabase.prototype.free = originalFree;
    }
  });

  expect(result.closeError).toBeUndefined();
  expect(result.syncError).toContain("deferred-close");
  expect(result.freeBeforeSettlement).toBe(0);
  expect(result.freeAfterSettlement).toBe(1);
  expect(result.freeAfterSecondClose).toBe(1);
});

test("history rejects an oversized or non-byte receive without exposing payloads", async ({
  page,
}) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const errors: string[] = [];
    for (const received of [new Uint8Array(1024 * 1024 + 1).fill(65), { payload: "not bytes" }]) {
      const database = await Database.open("oversized-history-frame");
      try {
        await Reflect.apply(database.synchronizeHistory, database, [
          {
            canApply: () => true,
            send: async () => undefined,
            receive: async () => received,
          },
        ]);
        errors.push("unexpected success");
      } catch (error) {
        errors.push(error.message);
      } finally {
        database.close();
      }
    }
    return errors;
  });

  expect(result).toEqual([
    "transport error: received SQL history frame exceeds 1048576 bytes",
    "transport error: received SQL history frame must be a Uint8Array",
  ]);
});

test("history requires admission before touching ordered frames", async ({ page }) => {
  const result = await page.evaluate(async () => {
    const { Database } = window.sql;
    const database = await Database.open("history-admission");
    let calls = 0;
    const frames = {
      async send() {
        calls++;
      },
      async receive() {
        calls++;
        return new Uint8Array();
      },
    };
    const outcomes = [];
    try {
      for (const transport of [frames, { ...frames, canApply: () => false }]) {
        outcomes.push(
          await Reflect.apply(database.synchronizeHistory, database, [transport, "initiator"]).then(
            () => "accepted",
            (error: Error) => error.message
          )
        );
      }
    } finally {
      database.close();
    }
    return { outcomes, calls };
  });

  expect(result.outcomes).toEqual([
    "canApply callback is required",
    "local history apply cancelled",
  ]);
  expect(result.calls).toBe(0);
});
