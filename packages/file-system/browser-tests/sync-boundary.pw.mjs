import { expect, test } from "@playwright/test";

test("browser sync exposes only ordered methods and requires canApply", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const result = await page.evaluate(async () => {
    const wasm = await import("/packages/file-system/pkg/file_system_wasm.js");
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const methods = ({ prototype }) =>
      Object.getOwnPropertyNames(prototype)
        .filter((name) => name !== "constructor" && !name.startsWith("__"))
        .sort();
    const files = await FileSystem.open("missing-callback", {
      peerId: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
    });
    let calls = 0;
    let omitted = "";
    try {
      const sync = await files.attach("right");
      await sync.exchangeMetadata(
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
      omitted = `${error.kind} ${error.retryable}`;
    } finally {
      files.close();
    }
    return {
      control: methods(wasm.FileSystemHandle),
      sync: methods(wasm.SyncAttachmentHandle),
      wrapper: methods(FileSystem),
      omitted,
      calls,
    };
  });
  expect(result.control).toEqual([
    "attach",
    "client",
    "close",
    "free",
    "residency",
    "setResidency",
    "watchMetadataChanges",
  ]);
  expect(result.sync).toEqual([
    "acknowledge",
    "exchangeMetadata",
    "fetchFile",
    "free",
    "hasContent",
    "isCurrent",
    "localChanged",
    "selectContent",
    "serveFile",
  ]);
  expect(result.wrapper).toEqual([
    "attach",
    "client",
    "close",
    "onMetadataChange",
    "residency",
    "setResidency",
    "storageName",
  ]);
  expect(result.omitted).toBe("denied false");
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
    const leftSync = await left.attach(rightId);
    const rightSync = await right.attach(leftId);
    const expected = Uint8Array.from({ length: 150_123 }, (_, index) => index % 251);
    const written = await left.client().write("note", expected);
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
      await rightSync.selectContent(false);
      rightSync.acknowledge();
      await exchange((leftFrames, rightFrames) =>
        Promise.all([
          leftSync.exchangeMetadata(leftFrames, "initiator"),
          rightSync.exchangeMetadata(rightFrames, "responder"),
        ])
      );
      const selection = await rightSync.selectContent(false);
      let mismatch = "";
      function transfer(leftFrames, rightFrames) {
        return Promise.all([
          leftSync.serveFile("note", leftFrames),
          rightSync.fetchFile("note", rightFrames).catch((error) => {
            mismatch = String(error);
          }),
        ]);
      }
      await exchange(transfer, true);
      const rejected = mismatch;
      const retained = await right.client().hasContent("note");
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
      const visibleAfterFailedMove = await right.client().hasContent("note");
      mismatch = "";
      await exchange(transfer);
      const actual = await right.client().read("note");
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
    await local.client().write("note", new Uint8Array([1]));
    try {
      await local.attach("remote");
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
    await files.client().retireFile("images/late");
    await files.client().write("images/keep", Uint8Array.of(42));
    files.close();
  });
  await page.reload();
  const result = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const files = await FileSystem.openLocal("retired-attachment");
    try {
      await files.client().retireFile("images/late");
      const denied = await files
        .client()
        .write("images/late", Uint8Array.of(1))
        .then(
          () => false,
          (error) => error.kind === "denied"
        );
      return { denied, bytes: Array.from(await files.client().read("images/keep")) };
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
    const sync = await files.attach("right");
    window.metadataDeadline = sync
      .exchangeMetadata(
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
  expect(await page.evaluate(() => window.metadataDeadline)).toBe("connect");
});

test("OPFS preserves concurrent parent and child files after reopen", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const tree = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const leftId = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
    const rightId = "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c";
    const left = await FileSystem.open("hierarchy-left", { peerId: leftId });
    const right = await FileSystem.open("hierarchy-right", { peerId: rightId });
    const leftSync = await left.attach(rightId);
    const rightSync = await right.attach(leftId);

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

    await left.client().write("docs", new Uint8Array([7, 8]));
    await right.client().write("docs/readme.txt", new Uint8Array([9, 10]));
    await exchange((outgoing, incoming) =>
      Promise.all([
        leftSync.exchangeMetadata(outgoing, "initiator"),
        rightSync.exchangeMetadata(incoming, "responder"),
      ])
    );
    await exchange((outgoing, incoming) =>
      Promise.all([
        leftSync.serveFile("docs/.offs-conflict", outgoing),
        rightSync.fetchFile("docs/.offs-conflict", incoming),
      ])
    );
    left.close();
    right.close();

    const reopened = await FileSystem.open("hierarchy-right", { peerId: rightId });
    try {
      return {
        root: (await reopened.client().list("")).map(({ path }) => path),
        children: (await reopened.client().list("docs")).map(({ path }) => path),
        parentBytes: Array.from(await reopened.client().read("docs/.offs-conflict")),
        childBytes: Array.from(await reopened.client().read("docs/readme.txt")),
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
