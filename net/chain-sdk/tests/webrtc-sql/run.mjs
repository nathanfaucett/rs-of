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
const ice = turn && { iceServers: [turn], iceTransportPolicy: 'relay' };
const server = createServer(async (request, response) => {
  if (request.url === '/favicon.ico') return response.writeHead(204).end();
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
const [browserKey, nativeKey] = Array.from({ length: 2 }, () => {
  const seed = randomBytes(32);
  const privateKey = createPrivateKey({ key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), seed]), format: 'der', type: 'pkcs8' });
  const publicKey = Buffer.from(createPublicKey(privateKey).export({ format: 'jwk' }).x, 'base64url');
  return { seed, privateKey, publicKey };
}).sort((a, b) => Buffer.compare(a.publicKey, b.publicKey));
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
  const open = async () => {
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    const key = await page.evaluate(async ({ seed, chain, store, remote }) => {
      const wasm = await import('/ofdb_wasm.js');
      await wasm.default();
      const db = await wasm.SqlDatabase.open('webrtc-gate');
      const peer = new wasm.WebRtcSqlPeer(chain, 'test/webrtc-sql', Uint8Array.from(seed));
      peer.approve(Uint8Array.from(remote));
      peer.register_sql(store, db);
      window.gate = { wasm, db, peer, store, remote: Uint8Array.from(remote) };
      return [...peer.public_key()];
    }, { seed: [...browserKey.seed], chain, store, remote: [...nativeKey.publicKey] });
    assert.deepEqual(key, [...browserKey.publicKey]);
  };
  const query = sql => page.evaluate(sql => window.gate.db.client().execute(sql), sql);
  await open();
  await query('CREATE TABLE items (id UUID PRIMARY KEY, name TEXT)');
  await query("INSERT INTO items (name) VALUES ('retained'), ('deleted offline')");
  await query('CREATE TABLE payloads (id UUID PRIMARY KEY, body TEXT)');
  await query(`INSERT INTO payloads (body) VALUES ('${payload}')`);

  async function synchronize({ approved, edit = false, offerer = browserKey, answerer = nativeKey }) {
    await startRendezvous();
    const attempt = randomUUID();
    const offer = await page.evaluate(async ice => {
      window.gate.attempt = await window.gate.wasm.WebRtcSqlAttempt.gather(ice);
      return window.gate.attempt.sdp;
    }, ice);
    if (turn) assert.match(offer, / typ relay/);
    await publish(offerer, answerer, 'offer', attempt, offer);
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
    native.stdin.end(JSON.stringify({ path: `${dir}/native.redb`, seed: [...nativeKey.seed],
      remote: [...browserKey.publicKey], chain, store, approved, edit, turn, payload,
      offer: (await lookup(offerer, answerer, attempt)).offer }) + '\n');
    const { sdp } = await next();
    if (turn) assert.match(sdp, / typ relay/);
    await publish(answerer, offerer, 'answer', attempt, sdp);
    const { answer } = await lookup(offerer, answerer, attempt);
    const signalExit = once(signalProcess, 'exit');
    signalProcess.kill();
    await signalExit;
    const sync = page.evaluate(async answer => {
      const { peer, remote, store, attempt } = window.gate;
      await peer.synchronize(remote, store, attempt, answer);
    }, answer);
    if (approved) await sync.catch(async error => { console.error('native exit', await done); throw error; });
    else await assert.rejects(sync, /Chain admission denied/);
    const result = await next();
    assert.deepEqual(await done, [0, null]);
    return result;
  }
  assert.deepEqual(await synchronize({ approved: false }), { denied: true });
  const restored = await synchronize({ approved: true });
  assert.match(restored.rows, /retained/);
  assert.match(restored.rows, /deleted offline/);
  await open();
  await query("DELETE FROM items WHERE name = 'deleted offline'");
  await query("INSERT INTO items (name) VALUES ('browser offline')");
  const merged = await synchronize({ approved: true, edit: true });
  const browserRows = await query('SELECT name FROM items ORDER BY name');
  for (const rows of [merged.rows, browserRows]) {
    for (const name of ['retained', 'browser offline', 'native offline']) assert(rows.includes(name), rows);
    assert(!rows.includes('deleted offline'), rows);
  }
  console.log(`Chromium ${browser.version()} / native Chain SDK SQL: one-sided denial, restore, restart and merge/delete (${turn ? 'relay-only' : 'direct'})`);
} finally {
  signalProcess?.kill();
  native?.kill();
  await browser?.close();
  server.close();
  await rm(dir, { recursive: true, force: true });
}
