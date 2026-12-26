import { afterEach, expect, it, vi } from "vitest";
import { SqlFreshness } from "./sql-freshness.js";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("batches visible SQL attachments once a minute and stops when they detach", async () => {
  vi.useFakeTimers();
  const document = { visibilityState: "visible" };
  vi.stubGlobal("document", document);
  const checkSqlChanges = vi.fn(async () => ({ alpha: "first", beta: "second" }));
  const storage = { checkSqlChanges };
  const freshness = new SqlFreshness();
  const alpha = vi.fn();
  const beta = vi.fn();
  const denied = vi.fn();
  const detachAlpha = freshness.watch({ storage, id: () => "alpha", changed: alpha, denied });
  const detachBeta = freshness.watch({ storage, id: () => "beta", changed: beta, denied });

  await vi.advanceTimersByTimeAsync(59_999);
  expect(checkSqlChanges).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(1);
  expect(checkSqlChanges).toHaveBeenCalledExactlyOnceWith(
    ["alpha", "beta"],
    expect.any(AbortSignal)
  );
  expect(alpha).toHaveBeenCalledExactlyOnceWith("first");
  expect(beta).toHaveBeenCalledExactlyOnceWith("second");

  document.visibilityState = "hidden";
  await vi.advanceTimersByTimeAsync(60_000);
  expect(checkSqlChanges).toHaveBeenCalledTimes(1);

  document.visibilityState = "visible";
  detachAlpha();
  detachBeta();
  await vi.advanceTimersByTimeAsync(60_000);
  expect(checkSqlChanges).toHaveBeenCalledTimes(1);
  expect(denied).not.toHaveBeenCalled();
});
