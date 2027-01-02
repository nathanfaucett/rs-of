import { spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { test as base, expect } from "@playwright/test";

const test = base.extend({
  peers: async ({ browser }, use) => {
    const server = spawn(process.env.SIGNALING_SERVER_BIN ?? "target/debug/signaling-server", [], {
      env: { ...process.env, HOST: "127.0.0.1", PORT: "0" },
      stdio: ["ignore", "pipe", "inherit"],
    });
    const output = createInterface({ input: server.stdout });
    try {
      const { value: line } = await output[Symbol.asyncIterator]().next();
      if (!line) throw new Error("Signaling server did not start");
      const url = `ws://${line.split(" ").at(-1)}`;
      const contexts = await Promise.all([browser.newContext(), browser.newContext()]);
      try {
        const pages = await Promise.all(contexts.map((context) => context.newPage()));
        await Promise.all(pages.map((page) => page.goto("/package.json")));
        await use({ pages, url });
      } finally {
        await Promise.all(contexts.map((context) => context.close()));
      }
    } finally {
      output.close();
      server.kill();
    }
  },
});

async function join({ pages, url }) {
  const keys = await Promise.all(
    pages.map((page) =>
      page.evaluate(async (url) => {
        const { hex } = await import("/packages/sdk/esm/peer-identity.js");
        const { SignalingRoom } = await import("/packages/signaling-client/esm/room.js");
        const pair = await crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
        const publicKey = hex(new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey)));
        window.identity = {
          publicKey,
          sign: async (bytes) =>
            new Uint8Array(await crypto.subtle.sign("Ed25519", pair.privateKey, bytes)),
        };
        window.room = await SignalingRoom.join(url, "24".repeat(32));
        window.api = await import("/packages/sdk/esm/peer-transport.js");
        return publicKey;
      }, url)
    )
  );
  await Promise.all(
    pages.map((page, index) =>
      page.evaluate(
        async (peer) => {
          const { PeerApprovals } = await import("/packages/sdk/esm/peer-approvals.js");
          window.options = {
            peer,
            room,
            identity,
            approvals: new PeerApprovals(identity.publicKey, [peer]),
          };
        },
        keys[1 - index]
      )
    )
  );
}

async function connect([left, right], scope) {
  await right.evaluate((scope) => {
    window.accepted = api.acceptPeerTransport({ ...options, scope }).then((connection) => {
      window.connection = connection;
    });
    window.accepted.catch(() => {});
  }, scope);
  await Promise.all([
    left.evaluate(async (scope) => {
      window.connection = await api.openPeerTransport({ ...options, scope });
    }, scope),
    right.evaluate(() => accepted),
  ]);
}

const scope = (kind, protocol) => ({ protocol, kind, store: "owner-test", version: 1 });

test("KV retains offline updates and tombstones across restart and repeat exchange", async ({
  peers,
}) => {
  const { pages } = peers;
  const [left, right] = pages;
  const open = () =>
    Promise.all(
      pages.map((page) =>
        page.evaluate(async () => {
          const { Database } = await import("/packages/kv/esm/index.js");
          window.db = await Database.open("selected");
          window.client = db.client();
        })
      )
    );
  const exchange = async () => {
    await connect(pages, scope("kv", "kv-history"));
    await Promise.all(
      pages.map((page) =>
        page.evaluate(async () => {
          await db.synchronizeHistory(connection, connection.role);
        })
      )
    );
    await Promise.all(pages.map((page) => page.evaluate(() => connection.close())));
  };
  const rows = (page) =>
    page.evaluate(async () => (await client.scanAll()).map(({ key, value }) => [key, value]));
  await join(peers);
  await open();
  await left.evaluate(async () => {
    await client.set("deleted", "old");
    await client.set("updated", "old");
  });
  await exchange();
  expect(await rows(right)).toEqual([
    ["deleted", "old"],
    ["updated", "old"],
  ]);
  await left.evaluate(async () => {
    await client.delete("deleted");
    await client.set("updated", "new");
  });
  await right.evaluate(() => client.set("independent", "right"));
  await Promise.all(pages.map((page) => page.reload()));
  await join(peers);
  await open();
  expect(await rows(left)).toEqual([["updated", "new"]]);
  expect(await rows(right)).toEqual([
    ["deleted", "old"],
    ["independent", "right"],
    ["updated", "old"],
  ]);
  for (let attempt = 0; attempt < 2; attempt++) {
    await exchange();
    for (const page of pages)
      expect(await rows(page)).toEqual([
        ["independent", "right"],
        ["updated", "new"],
      ]);
  }
});

test("filesystem exchanges metadata, then fetches and reads file content separately", async ({
  peers,
}) => {
  const { pages } = peers;
  const [source, target] = pages;
  await join(peers);
  await Promise.all(
    pages.map((page) =>
      page.evaluate(async () => {
        const { FileSystem } = await import("/packages/file-system/esm/index.js");
        window.fs = await FileSystem.open("selected", { peerId: identity.publicKey });
        window.sync = await fs.attach(options.peer);
      })
    )
  );
  const content = Array.from({ length: 150_123 }, (_, index) => index % 251);
  await source.evaluate(
    (content) => fs.client().write("sample", Uint8Array.from(content)),
    content
  );
  await connect(pages, scope("filesystem", "filesystem-metadata"));
  await Promise.all(
    pages.map((page) => page.evaluate(() => sync.exchangeMetadata(connection, connection.role)))
  );
  expect(await target.evaluate(() => fs.client().entry("sample"))).toMatchObject({
    path: "sample",
  });
  await expect(target.evaluate(() => fs.client().read("sample"))).rejects.toThrow();
  await Promise.all(pages.map((page) => page.evaluate(() => connection.close())));
  const fileSession = scope("filesystem", "filesystem-file-session");
  await connect(pages, fileSession);
  await Promise.all([
    expect(source.evaluate(() => sync.serveFile("other", connection))).rejects.toThrow(),
    expect(target.evaluate(() => sync.fetchFile("sample", connection))).rejects.toThrow(),
  ]);
  await Promise.all(pages.map((page) => page.evaluate(() => connection.close())));
  await expect(target.evaluate(() => fs.client().read("sample"))).rejects.toThrow();

  await connect(pages, fileSession);
  await Promise.all([
    source.evaluate(() => sync.serveFile("sample", connection)),
    target.evaluate(() => sync.fetchFile("sample", connection)),
  ]);
  await Promise.all(pages.map((page) => page.evaluate(() => connection.close())));
  expect(await target.evaluate(async () => Array.from(await fs.client().read("sample")))).toEqual(
    content
  );
});

test("direct filesystem sync completes both turns and reconciles later edits", async ({
  peers,
}) => {
  const { pages } = peers;
  const [source, target] = pages;
  await join(peers);
  await Promise.all(
    pages.map((page) =>
      page.evaluate(async () => {
        const { FileSystem } = await import("/packages/file-system/esm/index.js");
        window.fs = await FileSystem.open("direct", { peerId: identity.publicKey });
      })
    )
  );
  await source.evaluate(async () => {
    await fs.client().write("\0", Uint8Array.of(1));
    await fs.client().write("\uFEFFname", Uint8Array.of(2));
  });
  await Promise.all(
    pages.map((page) =>
      page.evaluate(async () => {
        const { fileSystemPeer, watchFileSystemSync } = await import(
          "/packages/sdk/esm/fs-sync.js"
        );
        const controller = new AbortController();
        window.rounds = 0;
        window.watcher = watchFileSystemSync(fs, fileSystemPeer({ ...options, room: () => room }), {
          store: "direct",
          signal: controller.signal,
          onStatus: ({ status }) => {
            if (status === "synced") window.rounds++;
          },
        });
      })
    )
  );
  try {
    for (const page of pages) {
      await expect.poll(() => page.evaluate(() => rounds)).toBe(1);
    }
    expect(await target.evaluate(async () => Array.from(await fs.client().read("\0")))).toEqual([
      1,
    ]);
    expect(
      await target.evaluate(async () => Array.from(await fs.client().read("\uFEFFname")))
    ).toEqual([2]);

    await target.evaluate(() => fs.client().write("\uFEFFname", Uint8Array.of(3)));
    for (const page of pages) {
      await expect.poll(() => page.evaluate(() => rounds)).toBe(2);
    }
    expect(
      await source.evaluate(async () => Array.from(await fs.client().read("\uFEFFname")))
    ).toEqual([3]);
  } finally {
    await Promise.all(pages.map((page) => page.evaluate(() => watcher.close())));
  }
});

// More keys than one 256-entry inventory page, so catch-up spans several ranges.
const RANGE_KEYS = 300;

test("direct filesystem sync converges after sustained offline edits and an interrupted catch-up", async ({
  peers,
}) => {
  test.setTimeout(240_000);
  const { pages } = peers;
  const [source, target] = pages;
  await join(peers);
  await Promise.all(
    pages.map((page) =>
      page.evaluate(async () => {
        const { FileSystem } = await import("/packages/file-system/esm/index.js");
        const { fileSystemPeer, watchFileSystemSync } = await import(
          "/packages/sdk/esm/fs-sync.js"
        );
        window.fs = await FileSystem.open("sustained", { peerId: identity.publicKey });
        window.offline = false;
        window.drops = 0;
        window.dropAfter = undefined;
        const peer = fileSystemPeer({ ...options, room: () => room });
        const controller = new AbortController();
        window.status = undefined;
        window.watcher = watchFileSystemSync(
          fs,
          {
            ...peer,
            async connect(remote, scope, signal) {
              if (window.offline) throw new Error("Test Device is offline");
              const connection = await peer.connect(remote, scope, signal);
              let sent = 0;
              return {
                ...connection,
                get failure() {
                  return connection.failure;
                },
                send(frame) {
                  if (++sent === window.dropAfter) {
                    window.dropAfter = undefined;
                    window.drops++;
                    connection.close();
                  }
                  return connection.send(frame);
                },
              };
            },
          },
          {
            store: "sustained",
            signal: controller.signal,
            onStatus: ({ status }) => {
              window.status = status;
            },
          }
        );
      })
    )
  );

  const tree = (page) =>
    page.evaluate(async () => {
      const found = [];
      const pending = [""];
      while (pending.length) {
        for (const { path, meta } of await fs.client().list(pending.pop())) {
          if (meta.kind === "Directory") {
            // The bulk directories are empty. Walk only those that receive a file.
            if (!/^(source|target)-(?!1$)/.test(path)) pending.push(path);
            found.push([path, "directory"]);
          } else {
            const bytes = await fs.client().read(path);
            found.push([path, new TextDecoder().decode(bytes)]);
          }
        }
      }
      return found.sort(([a], [b]) => (a < b ? -1 : 1));
    });
  const converged = async () => {
    await expect
      .poll(
        async () => {
          const [a, b] = await Promise.all(
            pages.map((page) =>
              tree(page).then(
                (entries) => JSON.stringify(entries),
                (error) => `${page === source ? "source" : "target"}: ${error}`
              )
            )
          );
          return a === b && (await Promise.all(pages.map((p) => p.evaluate(() => status))));
        },
        { timeout: 90_000, intervals: [500, 1000] }
      )
      .toEqual(["synced", "synced"]);
    return tree(source);
  };
  const reconnect = async () => {
    await Promise.all(pages.map((page) => page.evaluate(() => (window.offline = false))));
    await Promise.all(pages.map((page) => page.evaluate(() => dispatchEvent(new Event("online")))));
  };
  const disconnect = () =>
    Promise.all(pages.map((page) => page.evaluate(() => (window.offline = true))));

  try {
    await source.evaluate(async () => {
      await fs.client().createDir("gone");
      await fs.client().createDir("moving");
      await fs.client().write("moving/a.txt", new TextEncoder().encode("a"));
    });
    await converged();

    await disconnect();
    for (const [index, page] of pages.entries()) {
      await page.evaluate(
        async ([side, count]) => {
          for (let i = 0; i < count; i++) await fs.client().createDir(`${side}-${i}`);
        },
        [index === 0 ? "source" : "target", RANGE_KEYS]
      );
    }
    await source.evaluate(async () => {
      const text = (value) => new TextEncoder().encode(value);
      await fs.client().delete("gone");
      await fs.client().write("shape", text("file"));
      await fs.client().rename("moving", "moved");
    });
    await target.evaluate(async () => {
      const text = (value) => new TextEncoder().encode(value);
      await fs.client().write("gone/kept.txt", text("kept"));
      await fs.client().write("shape/child.txt", text("child"));
      await fs.client().write("moving/b.txt", text("b"));
    });
    await source.evaluate(() => (window.dropAfter = 12));
    await target.evaluate(() => (window.dropAfter = 12));
    await reconnect();
    const first = await converged();
    expect(
      (await source.evaluate(() => drops)) + (await target.evaluate(() => drops))
    ).toBeGreaterThan(0);
    expect(first.filter(([path]) => /^(source|target)-/.test(path))).toHaveLength(2 * RANGE_KEYS);
    const files = first.filter(([, value]) => value !== "directory");
    expect(files.map(([, value]) => value).sort()).toEqual(["a", "b", "child", "file", "kept"]);

    // A second offline period starts from the retained checkpoints.
    await disconnect();
    await source.evaluate(() =>
      fs.client().write("gone/kept.txt", new TextEncoder().encode("kept again"))
    );
    await target.evaluate(async () => {
      await fs.client().delete("source-0");
      await fs.client().write("source-1/late.txt", new TextEncoder().encode("late"));
    });
    await reconnect();
    const second = await converged();
    expect(second.map(([path]) => path)).not.toContain("source-0");
    expect(second).toContainEqual(["gone/kept.txt", "kept again"]);
    expect(second).toContainEqual(["source-1/late.txt", "late"]);
  } finally {
    await Promise.all(pages.map((page) => page.evaluate(() => watcher.close())));
  }
});
