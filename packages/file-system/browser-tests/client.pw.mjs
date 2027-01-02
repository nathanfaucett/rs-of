import { expect, test } from "@playwright/test";

const url = "/packages/file-system/README.md";

/** Installs an adapter whose far side is another open File System. */
async function installRemote(page) {
  await page.goto(url);
  await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    window.FileSystem = FileSystem;
    window.answer = (response) => response;
    window.lost = [];
    window.lose = () => new Promise((resolve) => window.lost.push(resolve));
    window.connectRemote = async () => {
      const far = await FileSystem.inMemory();
      const link = { far, respond: window.answer, closed: 0, discarded: 0 };
      // A lost response still runs the operation on the far side.
      const forward =
        (target) =>
        (name) =>
        async (...values) => {
          const result = await target[name](...values);
          return link.respond(result);
        };
      const shared = [
        "entry",
        "hasContent",
        "read",
        "createFile",
        "write",
        "writeAt",
        "truncate",
        "append",
        "createDir",
        "list",
        "scan",
        "delete",
        "retireFile",
        "rename",
      ];
      const adapt = (target, names) =>
        Object.fromEntries(names.map((name) => [name, forward(target)(name)]));
      const client = far.client();
      link.files = FileSystem.connect({
        ...adapt(client, [...shared, "isDirectory", "revision", "localContentLen"]),
        async begin() {
          const transaction = await client.transaction();
          const begun = {
            ...adapt(transaction, [...shared, "commit", "rollback"]),
            close() {
              link.discarded++;
              transaction.close();
            },
          };
          return link.respond(begun);
        },
        close() {
          link.closed++;
        },
      });
      return link;
    };
    window.subjects = async (name) => {
      const link = await window.connectRemote();
      return {
        persistent: await FileSystem.openLocal(name),
        memory: await FileSystem.inMemory(),
        remote: link.files,
      };
    };
    window.kind = (operation) =>
      operation.then(
        () => "",
        (error) => error.kind
      );
  });
}

test("clients share committed state and close independently", async ({ page }) => {
  await installRemote(page);
  const results = await page.evaluate(async () => {
    const results = {};
    for (const [name, files] of Object.entries(await window.subjects("clients"))) {
      const first = files.client();
      const second = first.clone();
      const written = await first.write("a/note", Uint8Array.of(1, 2));
      first.close();
      results[name] = {
        closedClient: await window.kind(first.read("a/note")),
        shared: Array.from(await second.read("a/note")),
        sameEntry: (await second.entry("a/note")).meta.revision === written.meta.revision,
        directory: await second.isDirectory("a"),
      };
      const transaction = await second.transaction();
      await transaction.write("staged", Uint8Array.of(3));
      files.close();
      results[name].closedRoot = [
        await window.kind(second.read("a/note")),
        await window.kind(transaction.read("a/note")),
        await window.kind(transaction.commit()),
      ];
      try {
        files.client();
      } catch (error) {
        results[name].closedRoot.push(error.kind);
      }
    }
    const reopened = await window.FileSystem.openLocal("clients");
    const paths = (await reopened.client().list("")).map(({ path }) => path);
    reopened.close();
    return { results, paths };
  });
  const expected = {
    closedClient: "rejected",
    shared: [1, 2],
    sameEntry: true,
    directory: true,
    closedRoot: ["rejected", "rejected", "rejected", "rejected"],
  };
  expect(results).toEqual({
    results: { persistent: expected, memory: expected, remote: expected },
    paths: ["a"],
  });
});

test("a transaction commits together and reads its writes", async ({ page }) => {
  await installRemote(page);
  const results = await page.evaluate(async () => {
    const results = {};
    for (const [name, files] of Object.entries(await window.subjects("transaction"))) {
      const client = files.client();
      await client.write("old/file", Uint8Array.of(1));
      const transaction = await client.transaction();
      const created = await transaction.createFile("new");
      const revision = await transaction.writeAt(
        "new",
        created.meta.revision,
        1n,
        Uint8Array.of(7, 8)
      );
      await transaction.truncate("new", revision, 2n);
      await transaction.append("new", Uint8Array.of(9));
      await transaction.rename("old", "moved");
      await transaction.write("moved/file", Uint8Array.of(2));
      const failed = await window.kind(transaction.delete("moved"));
      const paths = async (source) => (await source.list("")).map(({ path }) => path);
      const staged = {
        paths: await paths(transaction),
        bytes: [...(await transaction.read("new"))],
      };
      const before = { paths: await paths(client), bytes: [...(await client.read("old/file"))] };
      await transaction.commit();
      results[name] = {
        failed,
        staged,
        before,
        after: { paths: await paths(client), bytes: [...(await client.read("new"))] },
        moved: [...(await client.read("moved/file"))],
        ended: await window.kind(transaction.commit()),
      };
      files.close();
    }
    return results;
  });
  const expected = {
    failed: "rejected",
    staged: { paths: ["moved", "new"], bytes: [0, 7, 9] },
    before: { paths: ["old"], bytes: [1] },
    after: { paths: ["moved", "new"], bytes: [0, 7, 9] },
    moved: [2],
    ended: "rejected",
  };
  expect(results).toEqual({ persistent: expected, memory: expected, remote: expected });
});

test("a transaction rolls back and becomes stale after another commit", async ({ page }) => {
  await installRemote(page);
  const results = await page.evaluate(async () => {
    const results = {};
    for (const [name, files] of Object.entries(await window.subjects("rollback"))) {
      const client = files.client();
      await client.write("file", Uint8Array.of(1));
      const rolled = await client.transaction();
      await rolled.write("file", Uint8Array.of(2));
      await rolled.rollback();
      const abandoned = await client.transaction();
      await abandoned.write("file", Uint8Array.of(3));
      abandoned.close();
      const stale = await client.transaction();
      await stale.write("file", Uint8Array.of(4));
      await client.createDir("winner");
      const kinds = [await window.kind(stale.read("file")), await window.kind(stale.commit())];
      results[name] = { kinds, bytes: [...(await client.read("file"))] };
      files.close();
    }
    return results;
  });
  const expected = { kinds: ["rejected", "rejected"], bytes: [1] };
  expect(results).toEqual({ persistent: expected, memory: expected, remote: expected });
});

test("rollback removes staged OPFS content", async ({ page }) => {
  await installRemote(page);
  const files = await page.evaluate(async () => {
    const root = "staged-content";
    const files = await window.FileSystem.openLocal(root);
    const client = files.client();
    const { meta } = await client.write("file", Uint8Array.of(1));
    const transaction = await client.transaction();
    await transaction.write("file", Uint8Array.of(2));
    const origin = await navigator.storage.getDirectory();
    const content = await (await origin.getDirectoryHandle(root)).getDirectoryHandle(meta.file_id);
    const names = async () => (await Array.fromAsync(content.keys())).sort();
    const staged = (await names()).length;
    await transaction.rollback();
    const deadline = Date.now() + 5_000;
    while ((await names()).length !== 1 && Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    const kept = (await names())[0] === meta.revision;
    files.close();
    return { staged, kept };
  });
  expect(files).toEqual({ staged: 2, kept: true });
});

test("a deadline limits remote waits and leaves the outcome unknown", async ({ page }) => {
  await installRemote(page);
  const result = await page.evaluate(async () => {
    const link = await window.connectRemote();
    const client = link.files.client();
    const limited = client.withDeadline(50n);
    await limited.write("file", Uint8Array.of(1));
    const transaction = await limited.transaction();
    await transaction.write("file", Uint8Array.of(2));
    link.respond = window.lose;
    const write = await window.kind(limited.write("other", Uint8Array.of(3)));
    link.respond = window.answer;
    const applied = await client.hasContent("other");
    const next = await limited.transaction();
    await next.write("file", Uint8Array.of(4));
    link.respond = window.lose;
    const commit = await next.commit().catch(({ kind, outcome }) => ({ kind, outcome }));
    link.respond = window.answer;
    const bytes = [...(await client.read("file"))];

    const local = await window.FileSystem.inMemory();
    const embedded = local.client().withDeadline(1n);
    await embedded.write("large", new Uint8Array(8 * 1024 * 1024));
    const length = await embedded.localContentLen("large");
    const invalid = [0n, -1n, 2n ** 64n, 5].map((ms) => {
      try {
        client.withDeadline(ms);
        return "";
      } catch (error) {
        return error.kind;
      }
    });
    local.close();
    link.files.close();
    const pending = link.closed;
    for (const resolve of window.lost) resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
    return { write, applied, commit, bytes, length, invalid, pending, closed: link.closed };
  });
  expect(result).toEqual({
    write: "timeout",
    applied: true,
    commit: { kind: "timeout", outcome: "unknown" },
    bytes: [4],
    length: 8n * 1024n * 1024n,
    invalid: ["validation", "validation", "validation", "validation"],
    pending: 0,
    closed: 1,
  });
});

test("local control is unsupported on a remote file system", async ({ page }) => {
  await installRemote(page);
  const result = await page.evaluate(async () => {
    const { remote, memory, persistent } = await window.subjects("control");
    const sync = (files) =>
      files.attach("peer").then(
        () => "",
        ({ kind, retryable }) => `${kind} ${retryable}`
      );
    let watch = "";
    try {
      remote.onMetadataChange(() => {});
    } catch (error) {
      watch = error.kind;
    }
    const result = {
      residency: await window.kind(remote.residency("")),
      setResidency: await window.kind(remote.setResidency("", "full")),
      watch,
      sync: [await sync(remote), await sync(memory), await sync(persistent)],
      names: [remote.storageName, memory.storageName, persistent.storageName],
    };
    for (const files of [remote, memory, persistent]) files.close();
    return result;
  });
  expect(result).toEqual({
    residency: "unsupported",
    setResidency: "unsupported",
    watch: "unsupported",
    sync: ["unsupported false", "unsupported false", "unsupported false"],
    names: [undefined, undefined, "control"],
  });
});

test("an attachment closes with its file system", async ({ page }) => {
  await installRemote(page);
  const result = await page.evaluate(async () => {
    const files = await window.FileSystem.open("attached", {
      peerId: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
    });
    const first = await files.attach("peer");
    const second = await files.attach("peer");
    await files.client().write("file", Uint8Array.of(1));
    await first.selectContent(false);
    first.acknowledge();
    const independent = (await second.selectContent(false)).files.length;
    first.close();
    const closed = await window.kind(first.selectContent(false));
    files.close();
    const error = await second.selectContent(false).catch((cause) => cause);
    const reopened = await window.FileSystem.openLocal("attached");
    reopened.close();
    return { independent, closed, kind: error.kind, retryable: error.retryable };
  });
  expect(result).toEqual({
    independent: 1,
    closed: "rejected",
    kind: "rejected",
    retryable: false,
  });
});

test("close rejects an attachment that is still opening", async ({ page }) => {
  await installRemote(page);
  const result = await page.evaluate(async () => {
    const files = await window.FileSystem.open("closing", {
      peerId: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
    });
    const pending = window.kind(files.attach("peer"));
    files.close();
    const kind = await pending;
    const reopened = await window.FileSystem.openLocal("closing");
    reopened.close();
    return kind;
  });
  expect(result).toBe("rejected");
});
