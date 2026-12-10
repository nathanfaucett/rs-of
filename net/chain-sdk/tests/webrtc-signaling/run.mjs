// External signaling probe, not a Chain SQL acceptance test.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { generateKeyPairSync, randomUUID, sign } from 'node:crypto';
import { createInterface } from 'node:readline';
import { pathToFileURL, fileURLToPath } from 'node:url';
import { resolve } from 'node:path';

const [playwright, chromium, python, base] = process.argv.slice(2);
const { chromium: driver } = await import(pathToFileURL(resolve(playwright)).href);
const ice = process.env.CHAIN_TEST_TURN && JSON.parse(process.env.CHAIN_TEST_TURN);
const bytes = uuid => Buffer.from(uuid.replaceAll('-', ''), 'hex');
const keys = Array.from({ length: 2 }, () => {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  return { publicKey: Buffer.from(publicKey.export({ format: 'jwk' }).x, 'base64url'), privateKey };
}).sort((a, b) => Buffer.compare(a.publicKey, b.publicKey));
const [offerer, answerer] = keys;
const chain = randomUUID();
const attempt = randomUUID();
const signalRoute = '/chain-rendezvous/webrtc/v1';
const control = (path, body) => fetch(new URL(path, base), {
  method: 'POST', body: JSON.stringify(body), signal: AbortSignal.timeout(5_000),
});
const lookup = async () => {
  const response = await control(signalRoute, { op: 'lookup', chain,
    offerer: offerer.publicKey.toString('hex'), answerer: answerer.publicKey.toString('hex') });
  assert.equal(response.status, 200);
  return response.json();
};
async function publish(sender, recipient, kind, sdp) {
  const key = { chain, endpoint: sender.publicKey.toString('hex') };
  const challenge = await control('/chain-rendezvous/v1', { op: 'challenge', key });
  assert.equal(challenge.status, 200);
  const nonce = await challenge.json();
  const transcript = Buffer.concat([Buffer.from('of-chain/webrtc-signal\x01'), bytes(chain),
    sender.publicKey, recipient.publicKey, Buffer.from(nonce), bytes(attempt),
    Buffer.from([Number(kind === 'answer')]), Buffer.from(sdp)]);
  const response = await control(signalRoute, { op: 'publish', key, nonce, attempt, kind, sdp,
    recipient: recipient.publicKey.toString('hex'), signature: [...sign(null, transcript, sender.privateKey)] });
  assert.equal(response.status, 204);
}

const browser = await driver.launch({ executablePath: chromium, headless: true });
let native;
try {
  const page = await browser.newPage();
  const offer = await page.evaluate(async ice => {
    const pc = new RTCPeerConnection(ice ? { iceServers: [ice], iceTransportPolicy: 'relay' } : {});
    window.probe = { pc, channel: pc.createDataChannel('signaling-probe', { ordered: true }) };
    await pc.setLocalDescription(await pc.createOffer());
    await new Promise((accept, reject) => {
      const timer = setTimeout(() => reject(new Error('Chromium ICE gathering timed out')), 15_000);
      const check = () => {
        if (pc.iceGatheringState !== 'complete') return;
        clearTimeout(timer);
        pc.removeEventListener('icegatheringstatechange', check);
        accept();
      };
      pc.addEventListener('icegatheringstatechange', check);
      check();
    });
    return pc.localDescription.sdp;
  }, ice);
  if (ice) assert.match(offer, / typ relay/);
  await publish(offerer, answerer, 'offer', offer);
  assert.deepEqual(await lookup(), { attempt, offer, answer: null });
  native = spawn(python, [fileURLToPath(new URL('./native.py', import.meta.url))],
    { stdio: ['pipe', 'pipe', 'inherit'] });
  const lines = createInterface({ input: native.stdout })[Symbol.asyncIterator]();
  native.stdin.write(JSON.stringify({ ice, offer: (await lookup()).offer }) + '\n');
  const answer = JSON.parse((await lines.next()).value);
  await publish(answerer, offerer, 'answer', answer);
  const pair = await lookup();
  assert.deepEqual(pair, { attempt, offer, answer });
  const selected = await page.evaluate(async sdp => {
    const { pc, channel } = window.probe;
    const ready = new Promise((accept, reject) => {
      const timer = setTimeout(() => reject(new Error('Chromium DataChannel open timed out')), 15_000);
      channel.onopen = () => { clearTimeout(timer); accept(); };
    });
    await pc.setRemoteDescription({ type: 'answer', sdp });
    await ready;
    const stats = await pc.getStats();
    const transport = [...stats.values()].find(item => item.selectedCandidatePairId);
    const selected = stats.get(transport.selectedCandidatePairId);
    return [stats.get(selected.localCandidateId).candidateType,
      stats.get(selected.remoteCandidateId).candidateType];
  }, pair.answer);
  assert.equal((await lines.next()).value, 'open');
  if (ice) assert.deepEqual(selected, ['relay', 'relay']);
  console.log(`Chromium ${browser.version()} / native aiortc DataChannel open; ICE: ${selected.join('/')}; no application data`);
} finally {
  native?.stdin.end();
  await browser.close();
}
