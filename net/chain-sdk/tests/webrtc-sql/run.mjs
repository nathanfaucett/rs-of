import { qualifyTrust } from './trust.mjs';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createPrivateKey, createPublicKey, randomBytes, randomUUID, sign } from 'node:crypto';
import { once } from 'node:events';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { createServer } from 'node:http';
import { createServer as reservePort } from 'node:net';
import { setTimeout as delay } from 'node:timers/promises';
import { resolve, sep } from 'node:path';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

const [playwright, chromium, pkg, nativeBinary, rendezvousBin] = process.argv.slice(2);
const { chromium: driver } = await import(pathToFileURL(resolve(playwright)).href);
const turn = process.env.CHAIN_TEST_TURN && JSON.parse(process.env.CHAIN_TEST_TURN);
const nativeOffers = process.env.CHAIN_TEST_NATIVE_OFFERS === '1';
const ice = turn && { iceServers: [turn], iceTransportPolicy: 'relay' };
const server = createServer(async (request, response) => {
  if (request.url === '/favicon.ico') return response.writeHead(204).end();
  if (request.method === 'POST' && ['/chain-rendezvous/v1', '/chain-rendezvous/webrtc/v1'].includes(request.url)) {
    try {
      const chunks = [];
      for await (const chunk of request) chunks.push(chunk);
      const upstream = await fetch(new URL(request.url, rendezvous), { method: 'POST', body: Buffer.concat(chunks) });
      return response.writeHead(upstream.status).end(Buffer.from(await upstream.arrayBuffer()));
    } catch { return response.writeHead(502).end(); }
  }
  if (request.url === '/') return response.end('<!doctype html><title>Chain SQL WebRTC</title>');
  const root = resolve(pkg);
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
const payload = randomBytes(48 * 1024).toString('hex');
function generateKey() {
  const seed = randomBytes(32);
  const privateKey = createPrivateKey({ key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), seed]), format: 'der', type: 'pkcs8' });
  const publicKey = Buffer.from(createPublicKey(privateKey).export({ format: 'jwk' }).x, 'base64url');
  return { seed, privateKey, publicKey };
}
const uuidBytes = uuid => Buffer.from(uuid.replaceAll('-', ''), 'hex');
let rendezvous;
let signalProcess;
async function startRendezvous() {
  const listener = reservePort();
  await new Promise(ok => listener.listen(0, '127.0.0.1', ok));
  const address = `127.0.0.1:${listener.address().port}`;
  await new Promise(ok => listener.close(ok));
  signalProcess = spawn(rendezvousBin, [address], { stdio: 'inherit' });
  rendezvous = `http://${address}/`;
  for (let i = 0; i < 100; i++) {
    try { await fetch(rendezvous, { signal: AbortSignal.timeout(500) }); return; } catch { await delay(25); }
  }
  throw new Error('rendezvous did not start');
}
const control = (path, body) => fetch(new URL(path, rendezvous), {
  method: 'POST', body: JSON.stringify(body), signal: AbortSignal.timeout(5_000),
});
async function publish(sender, recipient, kind, attempt, sdp) {
  const key = { chain, endpoint: sender.publicKey.toString('hex') };
  const challenge = await control('/chain-rendezvous/v1', { op: 'challenge', key });
  assert.equal(challenge.status, 200);
  const nonce = await challenge.json();
  const transcript = Buffer.concat([Buffer.from('of-chain/webrtc-signal\x01'), uuidBytes(chain),
    sender.publicKey, recipient.publicKey, Buffer.from(nonce), uuidBytes(attempt),
    Buffer.from([Number(kind === 'answer')]), Buffer.from(sdp)]);
  const response = await control('/chain-rendezvous/webrtc/v1', { op: 'publish', key, nonce, attempt, kind, sdp,
    recipient: recipient.publicKey.toString('hex'), signature: [...sign(null, transcript, sender.privateKey)] });
  assert.equal(response.status, 204);
}
async function lookup(offerer, answerer, attempt) {
  const response = await control('/chain-rendezvous/webrtc/v1', { op: 'lookup', chain,
    offerer: offerer.publicKey.toString('hex'), answerer: answerer.publicKey.toString('hex') });
  assert.equal(response.status, 200);
  const value = await response.json();
  assert.equal(value.attempt, attempt);
  return value;
}

const dir = await mkdtemp('.tmp/webrtc-sql-');
let browser;
let native;
try {
  await new Promise(ok => server.listen(0, '127.0.0.1', ok));
  browser = await driver.launch({ executablePath: chromium, headless: true });
  const page = await browser.newPage();
  page.on('console', item => { if (item.type() === 'error') console.error(item.text()); });
  const origin = `http://127.0.0.1:${server.address().port}/`;
  await page.goto(origin);
  await qualifyTrust(page, origin);
  if (nativeBinary) await qualifySql();
  if (process.env.CHAIN_TEST_VALIDATED === '1') {
    if (!rendezvousBin) throw new Error('validated test requires a rendezvous binary');
    await qualifyValidated(false);
    await qualifyValidated(true);
  }

  async function qualifyValidated(independent) {
    const chain = randomUUID();
    const pages = await Promise.all([browser.newPage(), browser.newPage()]);
    try {
      const open = async (tab, create) => {
        await tab.goto(origin);
        return tab.evaluate(async ({ chain, store, create }) => {
          const wasm = await import('/ofdb_wasm.js');
          await wasm.default();
          const db = await wasm.SqlDatabase.open('validated-gate');
          const peer = await wasm.WebRtcChainPeer[create ? 'create_local' : 'open_local']('validated', chain, 'test/validated-sql');
          const run = async sql => {
            const client = db.client();
            try { return await client.execute(sql); }
            finally { client.free(); }
          };
          peer.register_validated_sql(store, db, JSON.stringify([['items', 'id', [], ['name'], []]]), async stage => {
            const client = stage.client();
            try {
              await client.execute('SELECT name FROM items');
              if (window.rejectStage) throw new Error('rejected by test policy');
            } finally {
              client.free();
              stage.free();
            }
          });
          window.gate = { wasm, peer, store, run };
          return [...peer.public_key()];
        }, { chain, store, create });
      };
      const keys = await Promise.all(pages.map(tab => open(tab, true)));
      const offerer = Buffer.compare(Buffer.from(keys[0]), Buffer.from(keys[1])) < 0 ? 0 : 1;
      const answerer = 1 - offerer;
      const evaluate = (index, fn, arg) => pages[index].evaluate(fn, arg);
      const remote = index => keys[1 - index];
      await Promise.all(pages.map((_, i) => evaluate(i, key => window.gate.peer.approve(Uint8Array.from(key)), remote(i))));
      const init = (index, rows) => evaluate(index, async rows => {
        await window.gate.run('CREATE TABLE items (id UUID PRIMARY KEY, name TEXT)');
        await window.gate.run(rows);
      }, rows);
      await init(offerer, "INSERT INTO items (name) VALUES ('restore me'), ('delete offline')");
      if (independent) await init(answerer, "INSERT INTO items (name) VALUES ('independently created')");
      const exchange = async (revoke = false) => {
        // The router retains each attempt for its full TTL. Restart only rendezvous
        // between test attempts, without resetting either browser's retained state.
        if (signalProcess && signalProcess.exitCode === null && signalProcess.signalCode === null) {
          const exited = once(signalProcess, 'exit');
          signalProcess.kill();
          await exited;
        }
        await startRendezvous();
        const id = randomUUID();
        await evaluate(offerer, async ({ ice, key, id }) => {
          const gate = window.gate;
          gate.attempt = await gate.wasm.WebRtcChainAttempt.gather(ice);
          await gate.peer.publish_signal(Uint8Array.from(key), id, gate.attempt);
        }, { ice, key: remote(offerer), id });
        await evaluate(answerer, async ({ ice, key, id }) => {
          const gate = window.gate;
          const remote = Uint8Array.from(key);
          const hint = await gate.peer.lookup_signal(remote);
          if (hint.attempt !== id) throw new Error('unexpected offer attempt');
          gate.attempt = await gate.wasm.WebRtcChainAttempt.gather(ice, hint.offer);
          await gate.peer.publish_signal(remote, id, gate.attempt);
        }, { ice, key: remote(answerer), id });
        const answer = await evaluate(offerer, async ({ key, id }) => {
          const hint = await window.gate.peer.lookup_signal(Uint8Array.from(key));
          if (hint.attempt !== id) throw new Error('unexpected answer attempt');
          return hint.answer;
        }, { key: remote(offerer), id });
        if (revoke) {
          await evaluate(answerer, key => window.gate.peer.revoke(Uint8Array.from(key)), remote(answerer));
        }
        return Promise.allSettled(pages.map((_, i) => evaluate(i, ({ key, answer }) => {
          const { peer, store, attempt } = window.gate;
          return peer.synchronize(Uint8Array.from(key), store, attempt, answer);
        }, { key: remote(i), answer: i === offerer ? answer : undefined })));
      };
      const successfulExchange = async () => {
        const results = await exchange();
        for (const result of results) if (result.status === 'rejected') throw result.reason;
      };
      const query = index => evaluate(index, () => window.gate.run('SELECT name FROM items ORDER BY name'));
      if (!independent) {
        const denied = await exchange(true);
        assert(denied.every(result => result.status === 'rejected'));
        await assert.rejects(query(answerer));
        await evaluate(answerer, key => window.gate.peer.approve(Uint8Array.from(key)), remote(answerer));
        await evaluate(answerer, () => { window.rejectStage = true; });
        const rejected = await exchange();
        assert(rejected.every(result => result.status === 'rejected'));
        await assert.rejects(query(answerer));
        // The offerer journal now has a pending operation. Reopen both durable
        // databases and ACLs; retry must resolve it before staging fresh history.
        assert.deepEqual(await Promise.all(pages.map(tab => open(tab, false))), keys);
      }
      await successfulExchange();
      assert.match(await query(answerer), /restore me/);
      if (independent) assert.match(await query(offerer), /independently created/);
      await evaluate(offerer, () => window.gate.run("DELETE FROM items WHERE name = 'delete offline'"));
      await Promise.all(pages.map((_, i) => evaluate(i, index => window.gate.run(`INSERT INTO items (name) VALUES ('offline ${index}')`), i)));
      await successfulExchange();
      const left = await query(0);
      assert.equal(left, await query(1));
      assert.match(left, /offline 0/);
      assert.match(left, /offline 1/);
      assert.doesNotMatch(left, /delete offline/);
      console.log(`Chromium validated SQL: ${independent ? 'independent merge' : 'one-sided denial, rejected candidate, reload and pristine restore'}, offline inserts and deletion`);
    } finally {
      await Promise.all(pages.map(tab => tab.context().close()));
    }
  }

  async function qualifySql() {
    const open = async create => {
      await page.goto(origin);
      const key = await page.evaluate(async ({ create, chain, store }) => {
        const wasm = await import('/ofdb_wasm.js');
        await wasm.default();
        const db = await wasm.SqlDatabase.open('webrtc-gate');
        const peer = await wasm.WebRtcChainPeer[create ? 'create_local' : 'open_local']('gate', chain, 'test/webrtc-sql');
        peer.register_sql(store, db);
        window.gate = { wasm, db, peer, store };
        return [...peer.public_key()];
      }, { create, chain, store });
      return Buffer.from(key);
    };
    const query = sql => page.evaluate(sql => window.gate.db.client().execute(sql), sql);
    const browserKey = { publicKey: await open(true) };
    let nativeKey;
    for (let tries = 0; tries < 10_000; tries++) {
      nativeKey = generateKey();
      if ((Buffer.compare(nativeKey.publicKey, browserKey.publicKey) < 0) === nativeOffers) break;
      nativeKey = undefined;
    }
    assert(nativeKey, 'select the requested fixture key order');
    const remote = [...nativeKey.publicKey];
    const [offerer, answerer] = nativeOffers ? [nativeKey, browserKey] : [browserKey, nativeKey];
    const approveBrowser = () => page.evaluate(remote => window.gate.peer.approve(Uint8Array.from(remote)), remote);
    await approveBrowser();
    await query('CREATE TABLE items (id UUID PRIMARY KEY, name TEXT)');
    await query("INSERT INTO items (name) VALUES ('retained'), ('deleted offline')");
    await query('CREATE TABLE payloads (id UUID PRIMARY KEY, body TEXT)');
    await query(`INSERT INTO payloads (body) VALUES ('${payload}')`);

    async function stopRendezvous() {
      if (signalProcess.exitCode !== null || signalProcess.signalCode !== null) return;
      const signalExit = once(signalProcess, 'exit');
      signalProcess.kill();
      await signalExit;
    }
    await page.exposeFunction('stopRendezvous', stopRendezvous);
    async function gather(attempt, offer, mode) {
      const sdp = await page.evaluate(async ({ remote, attempt, ice, offer, mode }) => {
        const gate = window.gate;
        if (mode === 'revoke' || mode === 'drop') {
          const original = RTCPeerConnection.prototype.createDataChannel;
          RTCPeerConnection.prototype.createDataChannel = function (...args) {
            RTCPeerConnection.prototype.createDataChannel = original;
            const channel = original.apply(this, args);
            const pending = [];
            let handling = false;
            const decoder = new TextDecoder();
            // Pause at the first authenticated store attachment, before history apply.
            const handle = event => {
              if (!handling && !(event.data instanceof ArrayBuffer && event.data.byteLength === 31
                && decoder.decode(event.data.slice(0, 12)) === 'of-chain/sql')) return;
              event.stopImmediatePropagation();
              pending.push(event.data);
              if (handling) return;
              handling = true;
              gate.crossedAdmission = true;
              if (mode === 'revoke') {
                gate.action = gate.peer.revoke(Uint8Array.from(remote));
              } else {
                gate.action = window.stopRendezvous().then(() => {
                  channel.removeEventListener('message', handle);
                  for (const data of pending) channel.dispatchEvent(new MessageEvent('message', { data }));
                });
              }
            };
            channel.addEventListener('message', handle);
            return channel;
          };
        }
        gate.crossedAdmission = false;
        gate.action = undefined;
        gate.attempt = await gate.wasm.WebRtcChainAttempt.gather(ice, offer);
        await gate.peer.publish_signal(Uint8Array.from(remote), attempt, gate.attempt);
        return gate.attempt.sdp;
      }, { remote, attempt, ice, offer, mode });
      if (turn) assert.match(sdp, / typ relay/);
      return sdp;
    }

    async function synchronize({ mode, edit = false }) {
      await startRendezvous();
      const attempt = randomUUID();
      let offer;
      if (!nativeOffers) {
        await gather(attempt, undefined, mode);
        offer = (await lookup(offerer, answerer, attempt)).offer;
      }
      native = spawn(nativeBinary, ['--ignored', '--exact', 'native_chromium_sql_fixture', '--nocapture'],
        { stdio: ['pipe', 'pipe', 'inherit'] });
      const done = once(native, 'exit');
      const lines = createInterface({ input: native.stdout })[Symbol.asyncIterator]();
      const next = async () => {
        while (true) {
          const line = await lines.next();
          assert(!line.done, 'native fixture finished before its result');
          if (line.value.startsWith('WIRE ')) return JSON.parse(line.value.slice(5));
        }
      };
      const expectSuccess = mode === 'sync' || mode === 'drop';
      const config = JSON.stringify({ path: `${dir}/native.redb`, seed: [...nativeKey.seed],
        remote: [...browserKey.publicKey], chain, store, approved: mode !== 'one-sided',
        expect_success: expectSuccess, edit, turn, payload, offer }) + '\n';
      if (nativeOffers) native.stdin.write(config);
      else native.stdin.end(config);
      const { sdp } = await next();
      if (turn) assert.match(sdp, / typ relay/);
      let answer;
      if (nativeOffers) {
        await publish(offerer, answerer, 'offer', attempt, sdp);
        const hint = await page.evaluate(remote => window.gate.peer.lookup_signal(Uint8Array.from(remote)), remote);
        assert.equal(hint.attempt, attempt);
        const offerForBrowser = mode === 'substitute' ? substitute(hint.offer) : hint.offer;
        await gather(attempt, offerForBrowser, mode);
        const hintForNative = await lookup(offerer, answerer, attempt);
        native.stdin.end(JSON.stringify(hintForNative.answer) + '\n');
      } else {
        await publish(answerer, offerer, 'answer', attempt, sdp);
        const hint = await page.evaluate(remote => window.gate.peer.lookup_signal(Uint8Array.from(remote)), remote);
        assert.equal(hint.attempt, attempt);
        answer = mode === 'substitute' ? substitute(hint.answer) : hint.answer;
      }
      const sync = page.evaluate(async ({ answer, remote }) => {
        const { peer, store, attempt } = window.gate;
        await peer.synchronize(Uint8Array.from(remote), store, attempt, answer);
      }, { answer, remote });
      if (expectSuccess) await sync.catch(async error => { console.error('native exit', await done); throw error; });
      else await assert.rejects(sync, /Chain admission denied/);
      if (mode === 'revoke' || mode === 'drop') {
        assert(await page.evaluate(async () => { await window.gate.action; return window.gate.crossedAdmission; }));
      }
      if (mode === 'drop') assert(signalProcess.signalCode, 'rendezvous exited during the admitted session');
      else await stopRendezvous();
      const result = await next();
      assert.deepEqual(await done, [0, null]);
      return result;
    }
    function substitute(sdp) {
      const altered = sdp.replace(/(a=fingerprint:sha-256 )([a-f0-9]{2})/i,
        (_, prefix, octet) => prefix + (octet === '00' ? '01' : '00'));
      assert.notEqual(altered, sdp);
      return altered;
    }
    for (const mode of ['one-sided', 'substitute', 'revoke']) {
      assert.deepEqual(await synchronize({ mode }), { denied: true });
      console.log(`Chromium/native SQL denied ${mode}`);
    }
    await approveBrowser();
    const restored = await synchronize({ mode: 'drop' });
    assert.match(restored.rows, /retained/);
    assert.match(restored.rows, /deleted offline/);
    assert.deepEqual(await open(false), browserKey.publicKey);
    assert(await page.evaluate(remote => window.gate.peer.is_approved(Uint8Array.from(remote)), remote));
    await query("DELETE FROM items WHERE name = 'deleted offline'");
    await query("INSERT INTO items (name) VALUES ('browser offline')");
    const merged = await synchronize({ mode: 'sync', edit: true });
    const browserRows = await query('SELECT name FROM items ORDER BY name');
    for (const rows of [merged.rows, browserRows]) {
      for (const name of ['retained', 'browser offline', 'native offline']) assert(rows.includes(name), rows);
      assert(!rows.includes('deleted offline'), rows);
    }
    console.log(`Chromium ${browser.version()} / native Chain SDK SQL: admitted rendezvous loss, restore, restart and merge/delete (${nativeOffers ? 'native offers' : 'browser offers'}, ${turn ? 'relay-only' : 'direct'})`);
  }
} finally {
  signalProcess?.kill();
  native?.kill();
  await browser?.close();
  server.close();
  await rm(dir, { recursive: true, force: true });
}
