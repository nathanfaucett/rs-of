import { afterEach, expect, it, vi } from "vitest";
import { StorageFreshness } from "./storage-freshness.js";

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
  const freshness = new StorageFreshness();
  const alpha = vi.fn();
  const beta = vi.fn();
  const denied = vi.fn();
  const detachAlpha = freshness.watch({
    kind: "sql",
    storage,
    id: () => "alpha",
    changed: alpha,
    denied,
  });
  const detachBeta = freshness.watch({
    kind: "sql",
    storage,
    id: () => "beta",
    changed: beta,
    denied,
  });

  const getFileSystemWatermark = vi.fn(async () => "image");
  const changed = vi.fn();
  const files = { getFileSystemWatermark };
  const detachFiles = [1, 2].map(() =>
    freshness.watch({ kind: "filesystem", storage: files, id: () => "photos", changed, denied })
  );

  await vi.advanceTimersByTimeAsync(59_999);
  expect(checkSqlChanges).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(1);
  expect(checkSqlChanges).toHaveBeenCalledExactlyOnceWith(
    ["alpha", "beta"],
    expect.any(AbortSignal)
  );
  expect(getFileSystemWatermark).toHaveBeenCalledExactlyOnceWith("photos", expect.any(AbortSignal));
  expect(changed).toHaveBeenCalledTimes(2);
  expect(alpha).toHaveBeenCalledExactlyOnceWith("first");
  expect(beta).toHaveBeenCalledExactlyOnceWith("second");

  document.visibilityState = "hidden";
  await vi.advanceTimersByTimeAsync(60_000);
  expect(checkSqlChanges).toHaveBeenCalledTimes(1);

  document.visibilityState = "visible";
  detachAlpha();
  detachBeta();
  for (const detach of detachFiles) detach();
  await vi.advanceTimersByTimeAsync(60_000);
  expect(checkSqlChanges).toHaveBeenCalledTimes(1);
  expect(getFileSystemWatermark).toHaveBeenCalledTimes(1);
  expect(denied).not.toHaveBeenCalled();
});
