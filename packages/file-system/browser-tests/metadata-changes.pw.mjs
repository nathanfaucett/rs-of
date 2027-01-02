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
      await files.client().write("note.txt", new Uint8Array([1, 2, 3]));
      afterWrite = await waitForWake(0);
      await files.client().delete("note.txt");
      afterDelete = await waitForWake(afterWrite);
      // A write after the subscription ends does not wake the old listener.
      unsubscribe();
      await files.client().createDir("later");
      await files.client().write("later/note.txt", new Uint8Array([4]));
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

test("browser content checkpoint selects a replacement without a full scan", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const result = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const fs = await FileSystem.open("content-checkpoint", {
      peerId: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
    });
    await fs.client().write("a", Uint8Array.of(1));
    await fs.client().write("b", Uint8Array.of(2));
    const sync = await fs.attach("peer");
    try {
      await sync.selectContent(false);
      sync.acknowledge();
      const replacement = await fs.client().write("b", Uint8Array.of(3));
      const selection = await sync.selectContent(false);
      return { selection, revision: replacement.meta.revision };
    } finally {
      fs.close();
    }
  });
  expect(result.selection).toEqual({
    full: false,
    visited: 1,
    files: [{ path: "b", revision: result.revision, hasContent: true }],
  });
});

test("browser content reconciliation returns bounded pages after reopen", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const result = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const options = {
      peerId: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
    };
    const fs = await FileSystem.open("content-pages", options);
    for (let index = 0; index < 70; index++) {
      await fs.client().write(`file-${String(index).padStart(2, "0")}`, Uint8Array.of(index));
    }
    await fs.client().delete("file-63");
    fs.close();
    const reopened = await FileSystem.open("content-pages", options);
    const sync = await reopened.attach("peer");
    try {
      const first = await sync.selectContent(false);
      const second = await sync.selectContent(false);
      sync.acknowledge();
      const idle = await sync.selectContent(false);
      return {
        first: { visited: first.visited, more: first.more },
        second: { visited: second.visited, more: second.more },
        paths: [...first.files, ...second.files].map(({ path }) => path),
        idle: idle.visited,
      };
    } finally {
      reopened.close();
    }
  });
  expect(result.first).toEqual({ visited: 64, more: true });
  expect(result.second).toEqual({ visited: 6, more: undefined });
  expect(result.paths).toEqual(
    Array.from({ length: 70 }, (_, index) => `file-${String(index).padStart(2, "0")}`).filter(
      (path) => path !== "file-63"
    )
  );
  expect(result.idle).toBe(0);
});
