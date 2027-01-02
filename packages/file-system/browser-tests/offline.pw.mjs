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
    const entry = await fs.client().createFile("original.txt");
    await fs.client().write("original.txt", new TextEncoder().encode("saved offline"));
    await fs.client().rename("original.txt", "renamed.txt");
    await fs.client().createFile("remove.txt");
    await fs.client().delete("remove.txt");
    fs.close();

    const reopened = await window.openFiles();
    try {
      const entries = await reopened.client().list("");
      return {
        paths: entries.map(({ path }) => path),
        sameIdentity: entries[0]?.meta.file_id === entry.meta.file_id,
        content: new TextDecoder().decode(await reopened.client().read("renamed.txt")),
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
    await fs.client().write("file", new TextEncoder().encode("old revision"));
    const stale = (await fs.client().list(""))[0].meta.revision;
    await fs.client().write("file", new TextEncoder().encode("current revision"));
    const { file_id: id, revision } = (await fs.client().list(""))[0].meta;
    fs.close();

    const origin = await navigator.storage.getDirectory();
    const content = await origin.getDirectoryHandle(root);
    const directory = await content.getDirectoryHandle(id);
    const orphan = crypto.randomUUID();
    await directory.getFileHandle(orphan, { create: true });
    await directory.getFileHandle(`${orphan}.tmp`, { create: true });

    const reopened = await FileSystem.openLocal(root);
    try {
      const bytes = new TextDecoder().decode(await reopened.client().read("file"));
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

test("truncate publishes a new revision and reports local byte length", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const result = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const fs = await FileSystem.openLocal("truncate");
    try {
      const before = await fs.client().write("file", Uint8Array.of(1, 2, 3));
      const shorter = await fs.client().truncate("file", before.meta.revision, 2n);
      const shrunk = Array.from(await fs.client().read("file"));
      const shortLength = await fs.client().localContentLen("file");
      const longer = await fs.client().truncate("file", shorter, 4n);
      const after = await fs.client().entry("file");
      return {
        shrunk,
        extended: Array.from(await fs.client().read("file")),
        shortLength,
        longLength: await fs.client().localContentLen("file"),
        newRevisions: before.meta.revision !== shorter && shorter !== longer,
        current: after.meta.revision === longer,
        sameIdentity: before.meta.file_id === after.meta.file_id,
      };
    } finally {
      fs.close();
    }
  });
  expect(result).toEqual({
    shrunk: [1, 2],
    extended: [1, 2, 0, 0],
    shortLength: 2n,
    longLength: 4n,
    newRevisions: true,
    current: true,
    sameIdentity: true,
  });
});

test("truncate rejects invalid requests without changing the current revision", async ({
  page,
}) => {
  await page.goto("/packages/file-system/README.md");
  const result = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const fs = await FileSystem.openLocal("truncate-errors");
    const rejection = async (operation) => {
      try {
        await operation();
        return null;
      } catch (error) {
        return error.message;
      }
    };
    try {
      const { meta: before } = await fs.client().write("file", Uint8Array.of(1));
      const { meta: current } = await fs.client().write("file", Uint8Array.of(2, 3));
      const { meta: directory } = await fs.client().createDir("dir");
      return {
        stale: await rejection(() => fs.client().truncate("file", before.revision, 0n)),
        truncateDirectory: await rejection(() =>
          fs.client().truncate("dir", directory.revision, 0n)
        ),
        directoryLength: await rejection(() => fs.client().localContentLen("dir")),
        overflow: await rejection(() => fs.client().truncate("file", current.revision, 2n ** 64n)),
        unchanged: (await fs.client().revision("file")) === current.revision,
        bytes: Array.from(await fs.client().read("file")),
      };
    } finally {
      fs.close();
    }
  });
  expect(result).toEqual({
    stale: "file handle revision is stale",
    truncateDirectory: "path names a directory",
    directoryLength: "path names a directory",
    overflow: "length must fit in an unsigned 64-bit integer",
    unchanged: true,
    bytes: [2, 3],
  });
});

test("file operations expose validation and rejection categories", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const kinds = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const fs = await FileSystem.openLocal("error-categories");
    try {
      return await Promise.all([
        fs
          .client()
          .createFile("../invalid")
          .catch((error) => error.kind),
        fs
          .client()
          .read("missing")
          .catch((error) => error.kind),
      ]);
    } finally {
      fs.close();
    }
  });
  expect(kinds).toEqual(["validation", "rejected"]);
});

test("a waiting tab can reopen a root after the owner's pending write settles", async ({
  page,
  context,
}) => {
  const url = "/packages/file-system/README.md";
  await page.goto(url);
  const waiting = await context.newPage();
  await waiting.goto(url);
  try {
    await page.evaluate(async () => {
      const { FileSystem } = await import("/packages/file-system/esm/index.js");
      window.owner = await FileSystem.openLocal("close-pending");
    });
    const busy = await waiting.evaluate(async () => {
      const { FileSystem } = await import("/packages/file-system/esm/index.js");
      return FileSystem.openLocal("close-pending").then(
        (fs) => fs.close(),
        (error) => error.code
      );
    });
    expect(busy).toBe("root-locked");
    const closedKind = await page.evaluate(async () => {
      const fs = window.owner;
      const client = fs.client();
      const pending = client.write("file", Uint8Array.of(42));
      fs.close();
      fs.close();
      const kind = await client.read("file").catch((error) => error.kind);
      await pending;
      return kind;
    });
    expect(closedKind).toBe("rejected");
    const bytes = await waiting.evaluate(async () => {
      const { FileSystem } = await import("/packages/file-system/esm/index.js");
      const fs = await FileSystem.openLocal("close-pending");
      try {
        return Array.from(await fs.client().read("file"));
      } finally {
        fs.close();
      }
    });
    expect(bytes).toEqual([42]);
  } finally {
    await waiting.close();
  }
});
