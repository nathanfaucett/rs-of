// biome-ignore lint/correctness/noUndeclaredDependencies: Playwright is declared at the workspace root.
import { expect, test } from "@playwright/test";

test("browser file system wakes a local change subscriber on writes", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const peerId = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
  const result = await page.evaluate(async (peerId) => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const files = await FileSystem.open("change-wakeups", { peerId });
    let wakeups = 0;
    function waitForWake(previous) {
      const deadline = Date.now() + 5_000;
      return new Promise((resolve, reject) => {
        const check = () => {
          if (wakeups > previous) resolve(wakeups);
          else if (Date.now() > deadline) reject(new Error("no local change wakeup"));
          else setTimeout(check, 10);
        };
        check();
      });
    }
    let afterWrite = 0;
    let afterDelete = 0;
    let repeated = false;
    const unsubscribe = files.onMetadataChange(() => {
      wakeups += 1;
    });
    try {
      await files.write("note.txt", new Uint8Array([1, 2, 3]));
      afterWrite = await waitForWake(0);
      await files.delete("note.txt");
      afterDelete = await waitForWake(afterWrite);
      // A write after the subscription ends does not wake the old listener.
      unsubscribe();
      await files.createDir("later");
      await files.write("later/note.txt", new Uint8Array([4]));
      await new Promise((resolve) => setTimeout(resolve, 250));
      repeated = wakeups > afterDelete;
    } finally {
      unsubscribe();
      files.close();
    }
    let closedRejected = false;
    try {
      files.onMetadataChange(() => {});
    } catch {
      closedRejected = true;
    }
    return { afterWrite, afterDelete, afterUnsubscribe: wakeups, repeated, closedRejected };
  }, peerId);
  expect(result.afterWrite).toBeGreaterThan(0);
  expect(result.afterDelete).toBeGreaterThan(result.afterWrite);
  expect(result.repeated).toBe(false);
  expect(result.closedRejected).toBe(true);
});
