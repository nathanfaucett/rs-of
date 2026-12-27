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
      })
    )
  );
  const content = Array.from({ length: 150_123 }, (_, index) => index % 251);
  await source.evaluate((content) => fs.write("sample", Uint8Array.from(content)), content);
  await connect(pages, scope("filesystem", "filesystem-metadata"));
  await Promise.all(
    pages.map((page) =>
      page.evaluate(() => fs.exchangeMetadata(options.peer, connection, connection.role))
    )
  );
  expect(await target.evaluate(() => fs.entry("sample"))).toMatchObject({ path: "sample" });
  await expect(target.evaluate(() => fs.read("sample"))).rejects.toThrow();
  await Promise.all(pages.map((page) => page.evaluate(() => connection.close())));
  const fileSession = scope("filesystem", "filesystem-file-session");
  await connect(pages, fileSession);
  await Promise.all([
    expect(
      source.evaluate(() => fs.serveFile("other", options.peer, connection))
    ).rejects.toThrow(),
    expect(
      target.evaluate(() => fs.fetchFile("sample", options.peer, connection))
    ).rejects.toThrow(),
  ]);
  await Promise.all(pages.map((page) => page.evaluate(() => connection.close())));
  await expect(target.evaluate(() => fs.read("sample"))).rejects.toThrow();

  await connect(pages, fileSession);
  await Promise.all([
    source.evaluate(() => fs.serveFile("sample", options.peer, connection)),
    target.evaluate(() => fs.fetchFile("sample", options.peer, connection)),
  ]);
  await Promise.all(pages.map((page) => page.evaluate(() => connection.close())));
  expect(await target.evaluate(async () => Array.from(await fs.read("sample")))).toEqual(content);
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
    await fs.write("\0", Uint8Array.of(1));
    await fs.write("\uFEFFname", Uint8Array.of(2));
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
    expect(await target.evaluate(async () => Array.from(await fs.read("\0")))).toEqual([1]);
    expect(await target.evaluate(async () => Array.from(await fs.read("\uFEFFname")))).toEqual([2]);

    await target.evaluate(() => fs.write("\uFEFFname", Uint8Array.of(3)));
    for (const page of pages) {
      await expect.poll(() => page.evaluate(() => rounds)).toBe(2);
    }
    expect(await source.evaluate(async () => Array.from(await fs.read("\uFEFFname")))).toEqual([3]);
  } finally {
    await Promise.all(pages.map((page) => page.evaluate(() => watcher.close())));
  }
});
