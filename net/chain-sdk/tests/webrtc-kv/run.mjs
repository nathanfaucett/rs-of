import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createPrivateKey, createPublicKey, randomBytes, randomUUID } from 'node:crypto';
import { once } from 'node:events';
import { mkdtemp, readFile, readdir, rm } from 'node:fs/promises';
import { createServer } from 'node:http';
import { resolve, sep } from 'node:path';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

const [playwright, chromium, pkg, nativeBinary] = process.argv.slice(2);
assert(playwright && chromium && pkg && nativeBinary, 'expected Playwright module, Chromium binary, WASM package, and native fixture');
const { chromium: driver } = await import(pathToFileURL(resolve(playwright)).href);
const turn = process.env.CHAIN_TEST_TURN && JSON.parse(process.env.CHAIN_TEST_TURN);
const nativeOffers = process.env.CHAIN_TEST_NATIVE_OFFERS === '1';
const ice = turn && { iceServers: [turn], iceTransportPolicy: 'relay' };
const root = resolve(pkg);
const server = createServer(async (request, response) => {
  if (request.url === '/') return response.end('<!doctype html><title>Chain KV WebRTC</title>');
  const file = resolve(root, `.${request.url}`);
  if (!file.startsWith(root + sep)) return response.writeHead(404).end();
  try {
    const bytes = await readFile(file);
    response.setHeader('Content-Type', file.endsWith('.wasm') ? 'application/wasm' : 'application/javascript');
    response.end(bytes);
  } catch { response.writeHead(404).end(); }
});

const chain = randomUUID();
const store = randomUUID();
const retained = `large:${randomBytes(48 * 1024).toString('hex')}`;
const dir = await mkdtemp('.tmp/webrtc-kv-');
let browser;
let page;
let native;
try {
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  const origin = `http://127.0.0.1:${server.address().port}/`;
  async function open(create) {
    await browser?.close();
    browser = await driver.launchPersistentContext(`${dir}/profile`, { executablePath: chromium, headless: true });
    [page] = browser.pages();
    await page.goto(origin);
    return page.evaluate(async ({ create, chain, store }) => {
      const wasm = await import('/ofdb_wasm.js');
      await wasm.default();
      const db = await wasm.KvDatabase.open('chain-kv');
      const peer = await wasm.WebRtcChainPeer[create ? 'create_local' : 'open_local']('kv', chain, 'test/webrtc-kv');
      peer.register_kv(store, db);
      try {
        peer.register_kv(store, db);
        throw Error('duplicate KV registration was accepted');
      } catch (error) {
        if (!error.message.includes('invalid Chain or store registration')) throw error;
      }
      window.gate = { wasm, client: db.client(), peer, store };
      return [...peer.public_key()];
    }, { create, chain, store });
  }
  const browserKey = await open(true);
  const adapterPath = (await readdir(root, { recursive: true }))
    .find(path => path.startsWith('snippets/') && path.endsWith('/src/webrtc/browser.js'));
  assert(adapterPath, 'WASM build must ship the production browser adapter');
  await page.evaluate(async path => {
    const { BrowserChannel } = await import(`/${path}`);
    const channel = new BrowserChannel(undefined, 16, 2);
    const deadline = new Promise((_, reject) => setTimeout(() => reject(Error('pending receive timed out')), 5_000));
    const within = operation => Promise.race([operation, deadline]);
    const pending = channel.receive().then(() => false, () => true);
    const concurrent = await within(channel.receive().then(() => false, () => true));
    channel.close();
    if (!concurrent || !(await within(pending))) throw Error('pending reads must reject on close');
    for (const sizes of [[17], [16, 16, 1]]) {
      const bounded = new BrowserChannel(undefined, 16, 2);
      for (const size of sizes) bounded.dc.dispatchEvent(new MessageEvent('message', { data: new ArrayBuffer(size) }));
      if (!bounded.closed || bounded.queue.length) throw Error('oversize input must close and clear the queue');
    }
    const eof = new BrowserChannel(undefined, 16, 2);
    const end = eof.receive();
    eof.close(true);
    if (await within(end) !== null) throw Error('clean close must wake a pending read with EOF');
  }, adapterPath);
  let seed;
  let remote;
  for (let i = 0; i < 10_000; i++) {
    const candidate = randomBytes(32);
    const key = createPrivateKey({ key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), candidate]), format: 'der', type: 'pkcs8' });
    const publicKey = Buffer.from(createPublicKey(key).export({ format: 'jwk' }).x, 'base64url');
    if ((Buffer.compare(publicKey, Buffer.from(browserKey)) < 0) === nativeOffers) {
      seed = [...candidate];
      remote = [...publicKey];
      break;
    }
  }
  assert(seed, 'select fixture key order');
  const approve = () => page.evaluate(remote => window.gate.peer.approve(Uint8Array.from(remote)), remote);
  const isApproved = () => page.evaluate(remote => window.gate.peer.is_approved(Uint8Array.from(remote)), remote);
  const put = (key, value) => page.evaluate(({ key, value }) => window.gate.client.set(key, JSON.stringify(value)), { key, value });
  const remove = key => page.evaluate(key => window.gate.client.delete(key), key);
  const get = key => page.evaluate(async key => JSON.parse(await window.gate.client.get(key) ?? 'null'), key);

  async function gather(offer, revoke) {
    const sdp = await page.evaluate(async ({ ice, offer, revoke, remote }) => {
      const gate = window.gate;
      if (revoke) {
        const create = RTCPeerConnection.prototype.createDataChannel;
        RTCPeerConnection.prototype.createDataChannel = function (...args) {
          RTCPeerConnection.prototype.createDataChannel = create;
          const channel = create.apply(this, args);
          let paused = false;
          channel.addEventListener('message', event => {
            if (!paused && event.data instanceof ArrayBuffer &&
              new TextDecoder().decode(event.data.slice(0, 11)) === 'of-chain/kv') {
              paused = true;
              // Hold the admitted attachment so revocation must cancel a pending receive.
              gate.revoked = gate.peer.revoke(Uint8Array.from(remote));
            }
            if (paused) event.stopImmediatePropagation();
          });
          gate.channel = channel;
          return channel;
        };
      }
      gate.attempt = await gate.wasm.WebRtcChainAttempt.gather(ice, offer);
      return gate.attempt.sdp;
    }, { ice, offer, revoke, remote });
    if (turn) assert.match(sdp, / typ relay/);
    return sdp;
  }

  async function sync({ approved = true, edit = false, revoke = false, success = true, nativeStore = store } = {}) {
    const offer = nativeOffers ? undefined : await gather(undefined, revoke);
    native = spawn(nativeBinary, ['--ignored', '--exact', 'native_chromium_kv_fixture', '--nocapture'],
      { stdio: ['pipe', 'pipe', 'inherit'] });
    const exit = once(native, 'exit');
    const lines = createInterface({ input: native.stdout })[Symbol.asyncIterator]();
    const config = JSON.stringify({ path: `${dir}/native.redb`, seed, remote: browserKey, chain, store: nativeStore, approved, edit, offer, turn });
    if (nativeOffers) native.stdin.write(`${config}\n`);
    else native.stdin.end(`${config}\n`);
    let line;
    do {
      line = await lines.next();
      assert(!line.done, 'native fixture did not produce SDP');
    } while (!line.value.startsWith('WIRE '));
    const { sdp } = JSON.parse(line.value.slice(5));
    if (turn) assert.match(sdp, / typ relay/);
    if (nativeOffers) native.stdin.end(`${JSON.stringify(await gather(sdp, revoke))}\n`);
    const exchange = page.evaluate(async ({ answer, remote }) => {
      const { peer, store, attempt } = window.gate;
      await peer.synchronize_kv(Uint8Array.from(remote), store, attempt, answer);
    }, { answer: nativeOffers ? undefined : sdp, remote });
    const observed = exchange.then(() => null, error => error.message);
    let result;
    const values = {};
    for await (const line of { [Symbol.asyncIterator]: () => lines }) {
      if (!line.startsWith('WIRE ')) continue;
      const item = JSON.parse(line.slice(5));
      if ('key' in item) values[item.key] = item.value;
      else result = item;
    }
    assert.deepEqual(await exit, [0, null]);
    native = undefined;
    const browserError = await observed;
    assert.equal(result?.success, success, `native error: ${result?.error}; browser error: ${browserError}`);
    assert.equal(browserError === null, success, browserError);
    if (revoke) {
      await page.evaluate(async () => {
        const { revoked } = window.gate;
        if (!revoked) throw Error('revocation did not reach the admitted attachment');
        await revoked;
      });
      await page.waitForFunction(() => window.gate.channel.readyState === 'closed', undefined, { timeout: 5_000 });
    }
    return values;
  }

  await approve();
  await put('retained', retained);
  await put('deleted', 'delete:later');
  await put('generation', 'gen:old');
  await put('updated', 'update:old');
  const empty = { retained: null, deleted: null, generation: null, updated: null, native: null, blocked: null };
  assert.deepEqual(await sync({ approved: false, success: false }), empty);
  assert.deepEqual(await sync({ nativeStore: randomUUID(), success: false }), empty);
  const initial = { ...empty, retained, deleted: 'delete:later', generation: 'gen:old', updated: 'update:old' };
  assert.deepEqual(await sync(), initial);
  assert.deepEqual(await open(false), browserKey);
  assert(await isApproved());
  assert.equal(await get('retained'), retained);

  await remove('generation');
  await put('generation', 'gen:new');
  await put('updated', 'update:new');
  const merged = { ...initial, deleted: null, generation: 'gen:new', updated: 'update:new', native: 'native:offline' };
  assert.deepEqual(await sync({ edit: true }), merged);
  for (const [key, value] of Object.entries(merged)) assert.equal(await get(key), value, key);

  await put('blocked', 'blocked:by revocation');
  assert.deepEqual(await sync({ revoke: true, success: false }), merged);
  assert.deepEqual(await open(false), browserKey);
  assert.equal(await isApproved(), false);
  assert.equal(await get('native'), 'native:offline');
  assert.equal(await get('blocked'), 'blocked:by revocation');
  assert.deepEqual(await sync({ success: false }), merged);
  console.log(`Chromium ${await page.evaluate(() => navigator.userAgent)} / native WebRTC KV passed (${nativeOffers ? 'native' : 'browser'} offers, ${turn ? 'TURN-only' : 'direct'})`);
} finally {
  native?.kill();
  await browser?.close();
  server.close();
  await rm(dir, { recursive: true, force: true });
}
