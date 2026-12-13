// biome-ignore lint/correctness/noUndeclaredDependencies: Playwright is declared at the workspace root.
import { expect, test } from "@playwright/test";

test("local file mutations survive offline reopen without a login", async ({ page, context }) => {
  await page.goto("/packages/file-system/README.md");
  await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    window.openFiles = () => FileSystem.openLocal("offline-crud");
    (await window.openFiles()).close();
  });
  await context.setOffline(true);
  const files = await page.evaluate(async () => {
    const fs = await window.openFiles();
    const entry = await fs.createFile("original.txt");
    await fs.write("original.txt", new TextEncoder().encode("saved offline"));
    await fs.rename("original.txt", "renamed.txt");
    await fs.createFile("remove.txt");
    await fs.delete("remove.txt");
    fs.close();

    const reopened = await window.openFiles();
    try {
      const entries = await reopened.list("");
      return {
        paths: entries.map(({ path }) => path),
        sameIdentity: entries[0]?.meta.file_id === entry.meta.file_id,
        content: new TextDecoder().decode(await reopened.read("renamed.txt")),
      };
    } finally {
      reopened.close();
    }
  });
  expect(files).toEqual({
    paths: ["renamed.txt"],
    sameIdentity: true,
    content: "saved offline",
  });
});

test("reopen reaps abandoned OPFS content and keeps current revisions", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const result = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const root = "publication-recovery";
    const fs = await FileSystem.openLocal(root);
    await fs.write("file", new TextEncoder().encode("old revision"));
    const stale = (await fs.list(""))[0].meta.revision;
    await fs.write("file", new TextEncoder().encode("current revision"));
    const { file_id: id, revision } = (await fs.list(""))[0].meta;
    fs.close();

    const origin = await navigator.storage.getDirectory();
    const content = await origin.getDirectoryHandle(root);
    const directory = await content.getDirectoryHandle(id);
    const orphan = crypto.randomUUID();
    await directory.getFileHandle(orphan, { create: true });
    await directory.getFileHandle(`${orphan}.tmp`, { create: true });

    const reopened = await FileSystem.openLocal(root);
    try {
      const bytes = new TextDecoder().decode(await reopened.read("file"));
      const files = (await Array.fromAsync(directory.keys())).sort();
      await reopened.setResidency("file", "passthrough");
      const evicted = !(await Array.fromAsync(content.keys())).includes(id);
      return { bytes, files, revision, stale, evicted };
    } finally {
      reopened.close();
    }
  });
  expect(result.stale).not.toBe(result.revision);
  expect(result.bytes).toBe("current revision");
  expect(result.files).toEqual([result.revision]);
  expect(result.evicted).toBe(true);
});
