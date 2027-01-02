import { spawn } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { test as base, expect } from "@playwright/test";
import { expectFiles, writeImages } from "./photo-corpus.ts";

const ORIGIN_PAGE = "/packages/sql/browser-tests/history-sync.html";
const STORE = "logger.images";
const ROOM = "ab".repeat(32);
const MIB = 1024 * 1024;
const CORPUS_MIB = 100;

base("a File System watcher without approved peers is idle", async ({ page }) => {
  await page.goto(ORIGIN_PAGE);
  const status = await page.evaluate(async () => {
    const { FileSystem } = await import("/packages/file-system/esm/index.js");
    const { PeerApprovals } = await import("/packages/sdk/esm/peer-approvals.js");
    const { fileSystemPeer, watchFileSystemSync } = await import("/packages/sdk/esm/fs-sync.js");
    const fs = await FileSystem.openLocal("idle");
    const identity = { publicKey: "12".repeat(32) };
    const peer = fileSystemPeer({
      room: () => undefined,
      identity,
      approvals: new PeerApprovals(identity.publicKey, []),
    });
    const controller = new AbortController();
    const done = Promise.withResolvers();
    const watcher = watchFileSystemSync(fs, peer, {
      store: "idle",
      signal: controller.signal,
      onStatus: ({ status }) => {
        if (["idle", "synced", "error"].includes(status)) done.resolve(status);
      },
    });
    const result = await done.promise;
    controller.abort();
    await watcher.close();
    fs.close();
    return result;
  });
  expect(status).toBe("idle");
});

const signalingServer = fileURLToPath(
  new URL("../../../target/debug/signaling-server", import.meta.url)
);
const test = base.extend({
  peers: async ({ browser, baseURL }, use) => {
    const server = spawn(process.env.SIGNALING_SERVER_BIN ?? signalingServer, [], {
      env: { ...process.env, HOST: "127.0.0.1", PORT: "0" },
      stdio: ["ignore", "pipe", "inherit"],
    });
    const output = createInterface({ input: server.stdout });
    try {
      const [line] = await Promise.race([
        once(output, "line", { signal: AbortSignal.timeout(10_000) }),
        once(server, "exit").then(([code]) => {
          throw new Error(`Signaling server exited (${code})`);
        }),
      ]);
      const address = /^listening on (127\.0\.0\.1:\d+)$/.exec(line)?.[1];
      if (!address) throw new Error(`Unexpected signaling server output: ${line}`);
      const contexts = await Promise.all([
        browser.newContext({ baseURL }),
        browser.newContext({ baseURL }),
      ]);
      try {
        const pages = await Promise.all(contexts.map((context) => context.newPage()));
        await Promise.all(pages.map((page) => page.goto(ORIGIN_PAGE)));
        await use({ pages, url: `ws://${address}` });
      } finally {
        await Promise.all(contexts.map((context) => context.close()));
      }
    } finally {
      output.close();
      server.kill();
    }
  },
});

async function prepare(page) {
  return page.evaluate(async () => {
    const { hex } = await import("/packages/sdk/esm/peer-identity.js");
    const pair = await crypto.subtle.generateKey("Ed25519", false, ["sign", "verify"]);
    const publicKey = hex(new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey)));
    window.identity = {
      publicKey,
      sign: async (bytes) =>
        new Uint8Array(await crypto.subtle.sign("Ed25519", pair.privateKey, bytes)),
    };
    return publicKey;
  });
}

test("an approved File System peer can connect after the first request", async ({ peers }) => {
  const keys = await Promise.all(peers.pages.map(prepare));
  await join(peers, keys);
  const [first, later] = keys[0] < keys[1] ? peers.pages : [...peers.pages].reverse();
  await later.evaluate(() => {
    window.firstRequest = Promise.withResolvers();
    const stop = room.onMessage(() => {
      stop();
      firstRequest.resolve();
    });
  });
  const roles = await Promise.all(
    [first, later].map((page) =>
      page.evaluate(async (wait) => {
        const { fileSystemPeer } = await import("/packages/sdk/esm/fs-sync.js");
        const peer = fileSystemPeer({ room: () => room, identity, approvals });
        if (wait) await firstRequest.promise;
        window.connection = await peer.connect(
          approvals.list()[0],
          {
            protocol: "of/filesystem/metadata",
            kind: "filesystem",
            store: "logger.images",
            version: 3,
          },
          AbortSignal.timeout(5_000)
        );
        return connection.role;
      }, page === later)
    )
  );
  expect(roles).toEqual(["initiator", "responder"]);
  await Promise.all(peers.pages.map((page) => page.evaluate(() => connection.close())));
});

async function openFileSystem(page, peerId) {
  await page.evaluate(
    async ([name, peerId]) => {
      const { FileSystem } = await import("/packages/file-system/esm/index.js");
      const { hex } = await import("/packages/sdk/esm/peer-identity.js");
      window.fs = await FileSystem.open(name, { peerId });
      const attach = fs.attach.bind(fs);
      fs.attach = async (peer) => {
        const sync = await attach(peer);
        const select = sync.selectContent.bind(sync);
        sync.selectContent = async (verify) => {
          const result = await select(verify);
          work.visited += result.visited;
          return result;
        };
        const fetch = sync.fetchFile.bind(sync);
        sync.fetchFile = (path, frames) => {
          work.requests++;
          if (!window.interruptContent) return fetch(path, frames);
          return fetch(path, {
            ...frames,
            async receive() {
              await frames.receive();
              window.interruptContent = false;
              controller.abort();
              throw new Error("Test interrupted the content response");
            },
          });
        };
        return sync;
      };
      window.fingerprint = async (path, bytes) => ({
        path,
        size: bytes.byteLength,
        sha256: hex(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))),
      });
    },
    [STORE, peerId]
  );
}

async function join({ pages, url }, keys) {
  await Promise.all(
    pages.map(async (page, i) => {
      const other = keys[1 - i];
      await page.evaluate(
        async ({ url, other, roomId }) => {
          const { SignalingRoom } = await import("/packages/signaling-client/esm/room.js");
          const { PeerApprovals } = await import("/packages/sdk/esm/peer-approvals.js");
          window.room = await SignalingRoom.join(url, roomId, { publicKey: identity.publicKey });
          window.approvals = new PeerApprovals(identity.publicKey, [other]);
        },
        { url, other, roomId: ROOM }
      );
      await page.waitForFunction(
        (other) => room.peers.some(({ metadata }) => metadata.publicKey === other),
        other,
        {
          timeout: 10_000,
        }
      );
    })
  );
}

async function syncImageReference([listener, opener], source, path) {
  for (const page of [listener, opener]) {
    await page.evaluate(
      async ({ path }) => {
        window.db = await sql.Database.open("attachment-reference");
        window.client = db.client();
        await db.replaceInitialRestoreTag(
          undefined,
          new TextEncoder().encode("attachment-reference"),
          () => true
        );
        await client.executeRaw("CREATE TABLE image_refs (path TEXT PRIMARY KEY)");
        if (path)
          await client.executeRaw("INSERT INTO image_refs VALUES ($1)", [
            { type: "text", value: path },
          ]);
      },
      { path: page === source ? path : undefined }
    );
  }
  for (const page of [listener, opener]) {
    await page.evaluate(async (listening) => {
      const { acceptPeerTransport, openPeerTransport } = await import(
        "/packages/sdk/esm/peer-transport.js"
      );
      const connect = listening ? acceptPeerTransport : openPeerTransport;
      window.sqlSession = connect({
        room,
        identity,
        approvals,
        peer: approvals.list()[0],
        scope: { protocol: "sql-history", kind: "sql", store: "attachment-reference", version: 7 },
        signal: AbortSignal.timeout(30_000),
      });
      sqlSession.catch(() => {});
    }, page === listener);
  }
  await Promise.all(
    [listener, opener].map((page) =>
      page.evaluate(async () => {
        const connection = await sqlSession;
        await db.synchronizeHistory(connection, connection.role);
      })
    )
  );
  await Promise.all(
    [listener, opener].map((page) =>
      page.evaluate(async () => {
        (await sqlSession).close();
      })
    )
  );
}

async function attachFileSystems(pages, timeout = 90_000) {
  for (const page of pages) {
    await page.evaluate(async (store) => {
      const { fileSystemPeer, watchFileSystemSync } = await import("/packages/sdk/esm/fs-sync.js");
      window.controller = new AbortController();
      window.rounds = [];
      const peer = fileSystemPeer({ room: () => room, approvals, identity });
      let lastScope;
      window.work = { visited: 0, sessions: 0, sentBytes: 0, requests: 0 };
      window.syncProgress = () => ({
        lastScope,
        work,
        rounds,
        roomClosed: room.closed.aborted,
      });
      window.watcher = watchFileSystemSync(
        fs,
        {
          ...peer,
          async connect(remote, scope, signal) {
            lastScope = scope;
            work.sessions++;
            const connection = await peer.connect(remote, scope, signal);
            return {
              ...connection,
              send(frame) {
                work.sentBytes += frame.byteLength;
                return connection.send(frame);
              },
            };
          },
        },
        {
          store,
          signal: controller.signal,
          onStatus: ({ status, error }) => {
            if (status === "synced") rounds.push({ status });
            if (status === "error") rounds.push({ status, error: error.message });
          },
        }
      );
    }, STORE);
  }
  const statuses = await Promise.all(
    pages.map(async (page) => {
      try {
        const result = await page.waitForFunction(
          () => rounds.find(({ status }) => status === "synced"),
          undefined,
          {
            polling: 100,
            timeout,
          }
        );
        const status = await result.jsonValue();
        return status.status === "synced" ? status : page.evaluate(() => syncProgress());
      } catch (cause) {
        const progress = await page.evaluate(() => syncProgress());
        return { timeout: String(cause), ...progress };
      }
    })
  );
  expect(statuses).toEqual([{ status: "synced" }, { status: "synced" }]);
}

async function recordWork(pages, testInfo, label, started) {
  const metrics = await Promise.all(
    pages.map((page) =>
      page.evaluate(async () => {
        const { default: init } = await import("/packages/file-system/pkg/file_system_wasm.js");
        const { memory } = await init();
        return { ...work, wasmHeapBytes: memory.buffer.byteLength };
      })
    )
  );
  testInfo.annotations.push({
    type: label,
    description: JSON.stringify({ ms: Math.round(performance.now() - started), metrics }),
  });
  return metrics;
}

async function disconnect(page) {
  await page.evaluate(async () => {
    controller.abort();
    await watcher.close();
    room.close();
  });
}

test("one idle approved peer write transfers bytes without a manual wake", async ({ peers }) => {
  const [source, target] = peers.pages;
  const keys = await Promise.all(peers.pages.map(prepare));
  await Promise.all(peers.pages.map((page, i) => openFileSystem(page, keys[i])));
  await join(peers, keys);
  await attachFileSystems(peers.pages);

  await source.evaluate(() => fs.client().write("one-sided.txt", new Uint8Array([7, 13])));
  await expect
    .poll(
      () =>
        target.evaluate(async () => {
          try {
            return [...(await fs.client().read("one-sided.txt"))];
          } catch {
            return null;
          }
        }),
      { timeout: 12_000 }
    )
    .toEqual([7, 13]);
  await Promise.all(peers.pages.map(disconnect));
});

test("approved peers visit only changed files and recover current bytes after reopen", async ({
  peers,
}, testInfo) => {
  const [source, target] = peers.pages;
  const keys = await Promise.all(peers.pages.map(prepare));
  await Promise.all(peers.pages.map((page, i) => openFileSystem(page, keys[i])));
  await source.evaluate(async () => {
    await fs.client().createDir("images");
    for (let i = 0; i < 160; i++) await fs.client().write(`images/${i}.jpg`, Uint8Array.of(i));
    await fs.client().createDir("album");
    await fs.client().write("album/cover.jpg", Uint8Array.of(159));
  });
  await join(peers, keys);
  const started = performance.now();
  await attachFileSystems(peers.pages, 180_000);
  const initial = await recordWork(peers.pages, testInfo, "initial restore", started);
  expect(initial.map(({ sessions, requests }) => [sessions, requests])).toEqual([
    [1, 0],
    [1, 161],
  ]);

  const round = async (label, action) => {
    await Promise.all(
      peers.pages.map((page) =>
        page.evaluate(() => {
          rounds.length = 0;
          work.visited = work.sessions = work.sentBytes = work.requests = 0;
        })
      )
    );
    const started = performance.now();
    await action();
    await Promise.all(
      peers.pages.map((page) =>
        page.waitForFunction(() => rounds.at(-1)?.status === "synced", undefined, {
          timeout: 20_000,
        })
      )
    );
    return recordWork(peers.pages, testInfo, label, started);
  };
  const idle = await round("idle", () => source.evaluate(() => dispatchEvent(new Event("online"))));
  expect(idle.map(({ visited, requests }) => [visited, requests])).toEqual([
    [0, 0],
    [0, 0],
  ]);
  const changed = await round("one edit", () =>
    source.evaluate(() => fs.client().write("images/0.jpg", Uint8Array.of(9, 8)))
  );
  expect(changed.reduce((sum, entry) => sum + entry.requests, 0)).toBe(1);
  expect(changed.every(({ visited }) => visited > 0 && visited < 20)).toBe(true);
  expect(await target.evaluate(async () => [...(await fs.client().read("images/0.jpg"))])).toEqual([
    9, 8,
  ]);

  await target.evaluate(() => {
    window.interruptContent = true;
  });
  await source.evaluate(() => fs.client().write("images/0.jpg", Uint8Array.of(1, 2, 3)));
  await target.waitForFunction(() => window.interruptContent === false, undefined, {
    timeout: 20_000,
  });
  await expect(target.evaluate(() => fs.client().read("images/0.jpg"))).rejects.toThrow();
  await Promise.all(peers.pages.map(disconnect));
  await Promise.all(
    peers.pages.map(async (page, i) => {
      await page.evaluate(() => fs.close());
      await openFileSystem(page, keys[i]);
    })
  );
  await source.evaluate(async () => {
    await fs.client().rename("album", "moved");
    await fs.client().write("images/0.jpg", Uint8Array.of(4, 6));
  });
  await target.evaluate(() => fs.client().write("other.jpg", Uint8Array.of(7, 3)));
  await join(peers, keys);
  await attachFileSystems(peers.pages);
  expect(await target.evaluate(async () => [...(await fs.client().read("images/0.jpg"))])).toEqual([
    4, 6,
  ]);
  expect(await source.evaluate(async () => [...(await fs.client().read("other.jpg"))])).toEqual([
    7, 3,
  ]);
  await expect(target.evaluate(() => fs.client().read("album/cover.jpg"))).rejects.toThrow();
  expect(
    await target.evaluate(async () => [...(await fs.client().read("moved/cover.jpg"))])
  ).toEqual([159]);

  await round("delete", () => source.evaluate(() => fs.client().delete("images/0.jpg")));
  await expect(target.evaluate(() => fs.client().read("images/0.jpg"))).rejects.toThrow();
  await Promise.all(peers.pages.map(disconnect));
});

// The second profile starts empty. This is peer-to-peer transfer, not OIDC/Storage restore.
test("approved Chromium peers restore a JPEG corpus, add images, merge offline additions, and reopen", async ({
  peers,
}, testInfo) => {
  const { pages } = peers;
  const [source, target] = pages;
  const keys = await Promise.all(pages.map(prepare));
  const responderFirst = keys[0] > keys[1] ? pages : [target, source];
  await Promise.all(pages.map((page, i) => openFileSystem(page, keys[i])));

  const corpus = await test.step("encode and store more than 100 MiB of JPEGs", async () => {
    const files = await writeImages(source, "initial", 1, CORPUS_MIB * MIB + 1);
    const bytes = files.reduce((sum, file) => sum + file.size, 0);
    testInfo.annotations.push({
      type: "corpus",
      description: `${files.length} JPEGs, ${bytes} bytes`,
    });
    expect(bytes).toBeGreaterThan(CORPUS_MIB * MIB);
    expect(new Set(files.map(({ sha256 }) => sha256)).size).toBe(files.length);
    await expectFiles(source, files);
    expect(
      await target.evaluate(() =>
        fs
          .client()
          .scan("")
          .then(({ entries }) => entries)
      )
    ).toEqual([]);
    return files;
  });

  await test.step("observe a synced SQL reference before File System content", async () => {
    await join(peers, keys);
    const { path } = corpus[0];
    await syncImageReference(responderFirst, source, path);
    expect(
      await target.evaluate(async () => {
        const [{ rows }] = await client.executeRaw("SELECT path FROM image_refs");
        return rows.map(([cell]) => cell.value);
      })
    ).toEqual([path]);
    await expect(target.evaluate((path) => fs.client().read(path), path)).rejects.toThrow();
  });

  await test.step("transfer the initial corpus into the clean profile", async () => {
    const started = performance.now();
    await attachFileSystems(responderFirst, 305_000);
    await recordWork(pages, testInfo, "JPEG restore", started);
    await expectFiles(target, corpus);
  });

  const incremental = await test.step("transfer an incremental image", async () => {
    const files = await writeImages(source, "incremental", 2);
    await expect
      .poll(
        () =>
          target.evaluate(
            (paths) =>
              Promise.all(paths.map((path) => fs.client().read(path))).then(
                () => true,
                () => false
              ),
            files.map(({ path }) => path)
          ),
        { timeout: 90_000 }
      )
      .toBe(true);
    await expectFiles(target, files);
    return files;
  });

  const offline =
    await test.step("merge disjoint images written with both peers disconnected", async () => {
      await Promise.all(pages.map(disconnect));
      await Promise.all(pages.map((page) => page.context().setOffline(true)));
      const [left, right] = await Promise.all([
        writeImages(source, "offline-source", 3),
        writeImages(target, "offline-target", 4),
      ]);
      await expect(
        source.evaluate((path) => fs.client().read(path), right[0].path)
      ).rejects.toThrow();
      await expect(
        target.evaluate((path) => fs.client().read(path), left[0].path)
      ).rejects.toThrow();
      await Promise.all(pages.map((page) => page.context().setOffline(false)));
      await join(peers, keys);
      await attachFileSystems(responderFirst);
      const files = [...left, ...right];
      await Promise.all(pages.map((page) => expectFiles(page, files)));
      return files;
    });

  await test.step("reload both profiles and reopen local content without sync", async () => {
    await Promise.all(pages.map(disconnect));
    await Promise.all(
      pages.map(async (page, i) => {
        await page.evaluate(() => fs.close());
        await page.reload();
        await openFileSystem(page, keys[i]);
        await expectFiles(page, [...corpus, ...incremental, ...offline]);
      })
    );
  });
});
