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
