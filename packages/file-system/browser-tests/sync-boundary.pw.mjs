// biome-ignore lint/correctness/noUndeclaredDependencies: Playwright is declared at the workspace root.
import { expect, test } from "@playwright/test";

test("browser sync exposes only ordered methods and requires canApply", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const result = await page.evaluate(async () => {
    const wasm = await import("/packages/file-system/pkg/file_system_wasm.js");
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const surface = [
      "announce",
      "fetch",
      "pump",
      "sync",
      "export_snapshots",
      "exchange_metadata",
      "fetch_file",
      "fetch_file_from",
      "serve_file",
    ].map((name) => [name, typeof wasm.FileSystemHandle.prototype[name]]);
    const files = await FileSystem.open("missing-callback", {
      peerId: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
    });
    let calls = 0;
    let omitted = "";
    try {
      await files.exchangeMetadata(
        "right",
        {
          async send() {
            calls++;
          },
          async receive() {
            calls++;
            return new Uint8Array();
          },
        },
        "initiator"
      );
    } catch (error) {
      omitted = String(error);
    } finally {
      files.close();
    }
    return {
      surface,
      wrapperExport: typeof FileSystem.prototype.exportSnapshots,
      omitted,
      calls,
    };
  });
  expect(result.surface).toEqual([
    ["announce", "undefined"],
    ["fetch", "undefined"],
    ["pump", "undefined"],
    ["sync", "undefined"],
    ["export_snapshots", "undefined"],
    ["exchange_metadata", "function"],
    ["fetch_file", "function"],
    ["fetch_file_from", "function"],
    ["serve_file", "function"],
  ]);
  expect(result.wrapperExport).toBe("undefined");
  expect(result.omitted).not.toBe("");
  expect(result.calls).toBe(0);
});

test("browser fetch verifies the full revision before publishing", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const result = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const leftId = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
    const rightId = "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c";
    const left = await FileSystem.open("explicit-left", { peerId: leftId });
    const right = await FileSystem.open("explicit-right", { peerId: rightId });
    const cursor = await right.openContentCursor();
    const expected = Uint8Array.from({ length: 150_123 }, (_, index) => index % 251);
    const written = await left.write("note", expected);
    function frames(port, corrupt = false) {
      const queue = [];
      let pending;
      port.onmessage = ({ data }) => {
        if (pending) {
          const resolve = pending;
          pending = undefined;
          resolve(data);
        } else {
          queue.push(data);
        }
      };
      return {
        canApply: () => true,
        async send(frame) {
          if (corrupt && frame.length > 1024) {
            frame = frame.slice();
            frame[frame.length - 1] ^= 1;
          }
          port.postMessage(frame);
        },
        async receive() {
          return (
            queue.shift() ??
            new Promise((resolve) => {
              pending = resolve;
            })
          );
        },
      };
    }
    async function exchange(run, corrupt = false) {
      const { port1, port2 } = new MessageChannel();
      try {
        await run(frames(port1, corrupt), frames(port2));
      } finally {
        port1.close();
        port2.close();
      }
    }
    try {
      await right.selectContent(cursor, false);
      cursor.acknowledge();
      await exchange((leftFrames, rightFrames) =>
        Promise.all([
          left.exchangeMetadata(rightId, leftFrames, "initiator"),
          right.exchangeMetadata(leftId, rightFrames, "responder"),
        ])
      );
      const selection = await right.selectContent(cursor, false);
      let mismatch = "";
      function transfer(leftFrames, rightFrames) {
        return Promise.all([
          left.serveFile("note", rightId, leftFrames),
          right.fetchFile("note", leftId, rightFrames).catch((error) => {
            mismatch = String(error);
          }),
        ]);
      }
      await exchange(transfer, true);
      const rejected = mismatch;
      const retained = await right.hasContent("note");
      const move = FileSystemFileHandle.prototype.move;
      FileSystemFileHandle.prototype.move = () => {
        throw new Error("injected OPFS publication failure");
      };
      try {
        await exchange(transfer);
      } finally {
        FileSystemFileHandle.prototype.move = move;
      }
      const failedMove = mismatch;
      const visibleAfterFailedMove = await right.hasContent("note");
      mismatch = "";
      await exchange(transfer);
      const actual = await right.read("note");
      return {
        selection,
        revision: written.meta.revision,
        rejected,
        retained,
        failedMove,
        visibleAfterFailedMove,
        retry: mismatch,
        matches:
          actual.length === expected.length && actual.every((byte, i) => byte === expected[i]),
      };
    } finally {
      cursor.free();
      left.close();
      right.close();
    }
  });
  expect(result).toEqual({
    revision: expect.any(String),
    selection: {
      files: [{ path: "note", revision: result.revision, hasContent: false }],
      full: false,
      visited: 1,
    },
    rejected: expect.stringContaining("content digest mismatch"),
    retained: false,
    failedMove: expect.stringContaining("injected OPFS publication failure"),
    visibleAfterFailedMove: false,
    retry: "",
    matches: true,
  });
});

test("browser sync needs an explicit valid peer key", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const result = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const invalid = ["local", "00".repeat(32), "A".repeat(64)];
    const errors = [];
    for (const peerId of invalid) {
      try {
        (await FileSystem.open("invalid-key", { peerId })).close();
        errors.push("");
      } catch (error) {
        errors.push(String(error));
      }
    }
    const local = await FileSystem.openLocal("local-only");
    await local.write("note", new Uint8Array([1]));
    try {
      await local.exchangeMetadata(
        "remote",
        {
          canApply: () => true,
          send: () => Promise.reject(new Error("unexpected send")),
          receive: () => Promise.reject(new Error("unexpected receive")),
        },
        "initiator"
      );
      errors.push("");
    } catch (error) {
      errors.push(String(error));
    } finally {
      local.close();
    }
    return errors;
  });
  for (const error of result.slice(0, 3)) expect(error).toContain("Ed25519 public key");
  expect(result[3]).toContain("local-only filesystem cannot synchronize");
});

test("retiring an absent immutable path survives browser reload", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const files = await FileSystem.openLocal("retired-attachment");
    await files.retireFile("images/late");
    await files.write("images/keep", Uint8Array.of(42));
    files.close();
  });
  await page.reload();
  const result = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const files = await FileSystem.openLocal("retired-attachment");
    try {
      await files.retireFile("images/late");
      const denied = await files.write("images/late", Uint8Array.of(1)).then(
        () => false,
        (error) => error.kind === "rejected"
      );
      return { denied, bytes: Array.from(await files.read("images/keep")) };
    } finally {
      files.close();
    }
  });
  expect(result).toEqual({ denied: true, bytes: [42] });
});

test("browser metadata deadline cancels a stalled receive", async ({ page }) => {
  await page.clock.install();
  await page.goto("/packages/file-system/README.md");
  await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const files = await FileSystem.open("metadata-deadline", {
      peerId: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
    });
    let waiting;
    const started = new Promise((resolve) => {
      waiting = resolve;
    });
    window.metadataDeadline = files
      .exchangeMetadata(
        "right",
        {
          canApply: () => true,
          async send() {},
          receive() {
            waiting();
            return new Promise(() => {});
          },
        },
        "initiator"
      )
      .then(
        () => "completed",
        (error) => error.kind
      )
      .finally(() => files.close());
    await started;
  });
  await page.clock.fastForward(121_000);
  expect(await page.evaluate(() => window.metadataDeadline)).toBe("rejected");
});

test("OPFS preserves concurrent parent and child files after reopen", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const tree = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const leftId = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
    const rightId = "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c";
    const left = await FileSystem.open("hierarchy-left", { peerId: leftId });
    const right = await FileSystem.open("hierarchy-right", { peerId: rightId });

    // Each side handles one ordered receive at a time.
    function frames(port) {
      const queue = [];
      let receive;
      port.onmessage = ({ data }) => {
        if (receive) {
          const resolve = receive;
          receive = undefined;
          resolve(data);
        } else {
          queue.push(data);
        }
      };
      return {
        canApply: () => true,
        async send(frame) {
          port.postMessage(frame);
        },
        async receive() {
          return (
            queue.shift() ??
            new Promise((resolve) => {
              receive = resolve;
            })
          );
        },
      };
    }

    async function exchange(run) {
      const { port1, port2 } = new MessageChannel();
      try {
        await run(frames(port1), frames(port2));
      } finally {
        port1.close();
        port2.close();
      }
    }

    await left.write("docs", new Uint8Array([7, 8]));
    await right.write("docs/readme.txt", new Uint8Array([9, 10]));
    await exchange((outgoing, incoming) =>
      Promise.all([
        left.exchangeMetadata(rightId, outgoing, "initiator"),
        right.exchangeMetadata(leftId, incoming, "responder"),
      ])
    );
    await exchange((outgoing, incoming) =>
      Promise.all([
        left.serveFile("docs/.offs-conflict", rightId, outgoing),
        right.fetchFile("docs/.offs-conflict", leftId, incoming),
      ])
    );
    left.close();
    right.close();

    const reopened = await FileSystem.open("hierarchy-right", { peerId: rightId });
    try {
      return {
        root: (await reopened.list("")).map(({ path }) => path),
        children: (await reopened.list("docs")).map(({ path }) => path),
        parentBytes: Array.from(await reopened.read("docs/.offs-conflict")),
        childBytes: Array.from(await reopened.read("docs/readme.txt")),
      };
    } finally {
      reopened.close();
    }
  });
  expect(tree).toEqual({
    root: ["docs"],
    children: ["docs/.offs-conflict", "docs/readme.txt"],
    parentBytes: [7, 8],
    childBytes: [9, 10],
  });
});
