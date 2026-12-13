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

test("explicit liveness callbacks permit ordered metadata exchange", async ({ page }) => {
  await page.goto("/packages/file-system/README.md");
  const result = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const left = await FileSystem.open("explicit-left", {
      peerId: "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
    });
    const right = await FileSystem.open("explicit-right", {
      peerId: "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
    });
    await left.write("note", new TextEncoder().encode("admitted"));
    const { port1, port2 } = new MessageChannel();
    function frames(port) {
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
    try {
      await Promise.all([
        left.exchangeMetadata("right", frames(port1), "initiator"),
        right.exchangeMetadata("left", frames(port2), "responder"),
      ]);
      return (await right.entry("note")).path;
    } finally {
      port1.close();
      port2.close();
      left.close();
      right.close();
    }
  });
  expect(result).toBe("note");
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
