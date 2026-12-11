import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { resolve, sep } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath, pathToFileURL } from "node:url";

const { chromium } = await import(pathToFileURL(process.argv[2]).href);
const [, , , , nativeBinary, chainPkg] = process.argv;
const root = new URL("../", import.meta.url);
const server = createServer(async (req, res) => {
  if (req.url === "/") return res.end("<!doctype html><title>Filesystem sync</title>");
  const chainRoot = chainPkg && resolve(chainPkg);
  let path;
  if (req.url.startsWith("/chain/") && chainRoot) {
    path = resolve(chainRoot, req.url.slice("/chain/".length));
    if (!path.startsWith(chainRoot + sep)) return res.writeHead(404).end();
  } else if (/^\/(esm|pkg)\/[\w.-]+$/.test(req.url) || req.url.startsWith("/pkg/snippets/")) {
    const url = new URL(`.${req.url}`, root);
    if (!url.href.startsWith(root.href)) return res.writeHead(404).end();
    path = fileURLToPath(url);
  } else return res.writeHead(404).end();
  try {
    const file = await readFile(path);
    res.setHeader(
      "Content-Type",
      req.url.endsWith(".wasm") ? "application/wasm" : "text/javascript"
    );
    res.end(file);
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
let browser;
try {
  browser = await chromium.launch({ executablePath: process.argv[3], headless: true });
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:${server.address().port}`);
  const expected = await page.evaluate(async () => {
    const { FileSystem, FileSyncError } = await import("/esm/index.js");
    const a = await FileSystem.open("source", "source");
    const b = await FileSystem.open("replica", "replica");
    const written = await a.write("example", new TextEncoder().encode("explicit content"));
    function side(local, remote) {
      return {
        signal: local.controller.signal,
        peers: () => [remote.id],
        async send(peer, frame) {
          if (peer !== remote.id) throw Error("peer");
          remote.metadata(local.id, frame);
        },
        async broadcast(frame) {
          await this.send(remote.id, frame);
        },
        subscribe(fn) {
          local.metadata = fn;
          return () => {
            local.metadata = undefined;
          };
        },
        subscribeSessions(fn) {
          local.operation = fn;
          return () => {
            local.operation = undefined;
          };
        },
        async openSession(peer, request) {
          if (peer !== remote.id) throw Error("peer");
          const call = (frame) =>
            new Promise((resolve) => {
              const responses = [];
              remote.operation(local.id, frame, (value) => {
                const response = JSON.parse(value);
                responses.push(response);
                if (!Object.hasOwn(response, "ReadChunk")) resolve(JSON.stringify(responses));
              });
            });
          return {
            opened: await call(JSON.stringify({ Open: JSON.parse(request) })),
            request: call,
          };
        },
      };
    }
    const left = { id: "source", controller: new AbortController() };
    const right = { id: "replica", controller: new AbortController() };
    const source = side(left, right),
      replica = side(right, left);
    await Promise.all([
      a.reconcile(source, "replica", false),
      b.reconcile(replica, "source", true),
    ]);
    const metadata = await b.entry("example");
    if ((await b.localContentLength("example")) !== null)
      throw Error("metadata counted as content");
    const serving = a.serveFiles(source).catch((error) => {
      if (!left.controller.signal.aborted) throw error;
    });
    async function mustFail(transport) {
      try {
        await b.fetch(transport, "example");
      } catch (err) {
        if (!(err instanceof FileSyncError) || err.kind !== "exchange") throw err;
        if ((await b.localContentLength("example")) !== null)
          throw Error("partial revision was published");
        return;
      }
      throw Error("expected fetch failure");
    }
    await mustFail({ ...replica, peers: () => [] });
    await mustFail({
      ...replica,
      async openSession(peer, request) {
        const session = await replica.openSession(peer, request);
        const opened = JSON.parse(session.opened);
        opened[0].Opened.revision = "00000000-0000-0000-0000-000000000000";
        return { ...session, opened: JSON.stringify(opened) };
      },
    });
    await mustFail({
      ...replica,
      async openSession(peer, request) {
        const session = await replica.openSession(peer, request);
        let reads = 0;
        return {
          ...session,
          async request(frame) {
            if (++reads === 2)
              return JSON.stringify([{ ReadChunk: [1] }, { ReadChunk: [2] }, "ReadEnd"]);
            return session.request(frame);
          },
        };
      },
    });
    await b.fetch(replica, "example");
    left.controller.abort();
    await serving;
    if (left.metadata || left.operation || right.metadata || right.operation)
      throw Error("subscriptions leaked");
    a.close();
    b.close();
    return { written: written.meta, metadata: metadata.meta };
  });
  assert.equal(expected.written.file_id, expected.metadata.file_id);
  assert.equal(expected.written.revision, expected.metadata.revision);
  await page.reload();
  assert.deepEqual(
    await page.evaluate(async () => {
      const { FileSystem } = await import("/esm/index.js");
      const fs = await FileSystem.open("replica", "replica");
      return [
        new TextDecoder().decode(await fs.read("example")),
        String(await fs.localContentLength("example")),
      ];
    }),
    ["explicit content", "16"]
  );
  console.log("Chromium: metadata and explicit content persist across reload");
  if (nativeBinary && chainPkg) await qualifyNative(page);
} finally {
  await browser?.close();
  await new Promise((ok) => server.close(ok));
}

async function qualifyNative(page) {
  const chain = randomUUID(),
    store = randomUUID();
  const remote = await page.evaluate(async (chain) => {
    const { default: init, WebRtcChainPeer, WebRtcChainAttempt } = await import("/chain/ofdb_wasm.js");
    await init();
    const { FileSystem, exchangeFilesystem } = await import("/esm/index.js");
    const trust = new WebRtcChainPeer(chain, "test/webrtc-filesystem");
    globalThis.syncFixture = { trust, WebRtcChainAttempt, FileSystem, exchangeFilesystem };
    return [...trust.public_key()];
  }, chain);
  const process = spawn(
    nativeBinary,
    [
      "--ignored",
      "--nocapture",
      "--exact",
      "filesystem_webrtc::native_chromium_filesystem_fixture",
    ],
    { stdio: ["pipe", "pipe", "inherit"] }
  );
  const exit = once(process, "exit");
  const output = createInterface({ input: process.stdout })[Symbol.asyncIterator]();
  const send = (message) => process.stdin.write(`${JSON.stringify(message)}\n`);
  async function next() {
    for (;;) {
      const { done, value } = await output.next();
      if (done) throw Error("Native fixture ended");
      if (value.startsWith("WIRE ")) return JSON.parse(value.slice(5));
      console.log(value);
    }
  }
  try {
    send({ chain, store, remote });
    const { key, meta } = await next();
    const browserOffers = Buffer.compare(Buffer.from(remote), Buffer.from(key)) < 0;
    const setup = async (content, selected = store, revoke = false, malformed = false) => {
      let offer;
      if (browserOffers)
        offer = await page.evaluate(async () => {
          const data = globalThis.syncFixture;
          data.attempt = await data.WebRtcChainAttempt.gather(undefined, undefined);
          return data.attempt.sdp;
        });
      send({ content, offer, revoke });
      const { sdp } = await next();
      if (!browserOffers)
        send(
          await page.evaluate(async (sdp) => {
            const data = globalThis.syncFixture;
            data.attempt = await data.WebRtcChainAttempt.gather(undefined, sdp);
            return data.attempt.sdp;
          }, sdp)
        );
      return page.evaluate(
        ({ key, selected, answer, content, malformed }) => {
          const { fs, trust, attempt, exchangeFilesystem } = globalThis.syncFixture;
          if (malformed)
            return trust.run_filesystem(
              attempt,
              Uint8Array.from(key),
              selected,
              content,
              answer,
              async (send, receive) => {
                await send("{}");
                await receive();
              }
            );
          return exchangeFilesystem(
            fs,
            key.map((n) => n.toString(16).padStart(2, "0")).join(""),
            (servesContent, work) =>
              trust.run_filesystem(
                attempt,
                Uint8Array.from(key),
                selected,
                servesContent,
                answer,
                work
              ),
            content ? { kind: "content", path: "example" } : { kind: "metadata" }
          );
        },
        { key, selected, answer: browserOffers ? sdp : undefined, content, malformed }
      );
    };
    await page.evaluate(async (key) => {
      const data = globalThis.syncFixture;
      data.fs = await data.FileSystem.open(
        "native-replica",
        [...data.trust.public_key()].map((n) => n.toString(16).padStart(2, "0")).join("")
      );
      await data.trust.approve(Uint8Array.from(key));
    }, key);
    await assert.rejects(setup(false, randomUUID()));
    assert.equal((await next()).ok, false);
    await setup(false);
    assert.deepEqual(await next(), { ok: true, error: null });
    assert.deepEqual(
      await page.evaluate(async () => {
        const { fs } = globalThis.syncFixture;
        const metadata = (await fs.entry("example")).meta;
        return [metadata.file_id, metadata.revision, await fs.localContentLength("example")];
      }),
      [meta.file_id, meta.revision, null]
    );
    await assert.rejects(setup(true, store, false, true));
    assert.equal((await next()).ok, false);
    await assert.rejects(setup(true, store, true));
    assert.equal((await next()).ok, false);
    assert.equal(
      await page.evaluate(() => globalThis.syncFixture.fs.localContentLength("example")),
      null
    );
    await setup(true);
    assert.deepEqual(await next(), { ok: true, error: null });
    await page.reload();
    assert.equal(
      await page.evaluate(async (peer) => {
        const { FileSystem } = await import("/esm/index.js");
        const fs = await FileSystem.open("native-replica", peer);
        const bytes = await fs.read("example");
        return bytes.every((n) => n === 231) ? bytes.length : 0;
      }, Buffer.from(remote).toString("hex")),
      140_000
    );
    console.log(
      `Chromium/native: ${browserOffers ? "browser" : "native"} offer, exact store, active revocation, fragmented content, reopen`
    );
    send({ stop: true });
    assert.equal((await exit)[0], 0);
  } finally {
    if (process.exitCode === null) process.kill();
  }
}
