import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';

export async function qualifyTrust(page, origin) {
  const chain = randomUUID();
  const name = randomUUID();
  const options = { chain, name };
  const first = await page.evaluate(async ({ chain, name }) => {
    const wasm = await import('/ofdb_wasm.js');
    await wasm.default();
    const { WebRtcChainPeer: Peer } = wasm;
    const other = new Peer(chain, 'test/trust');
    const remote = other.public_key();
    const peer = await Peer.create_local(name, chain, 'test/trust');
    await peer.approve(remote);
    const key = peer.public_key();
    let exclusive = false;
    try { await Peer.open_local(name, chain, 'test/trust'); } catch { exclusive = true; }
    return { key: [...key], remote: [...remote], exclusive };
  }, options);
  assert(first.exclusive, 'a second owner must not open the live trust record');
  await page.goto(origin);
  const next = await page.evaluate(async ({ chain, name, remote }) => {
    const wasm = await import('/ofdb_wasm.js');
    await wasm.default();
    const { WebRtcChainPeer: Peer } = wasm;
    const peer = await Peer.open_local(name, chain, 'test/trust');
    const approved = peer.is_approved(Uint8Array.from(remote));
    await peer.revoke(Uint8Array.from(remote));
    return { key: [...peer.public_key()], approved };
  }, { ...options, remote: first.remote });
  assert.deepEqual(next, { key: first.key, approved: true });
  await page.goto(origin);
  const last = await page.evaluate(async ({ chain, name, remote }) => {
    const wasm = await import('/ofdb_wasm.js');
    await wasm.default();
    const { WebRtcChainPeer: Peer } = wasm;
    let rejected = 0;
    for (const open of [
      () => Peer.open_local(name, chain, 'test/wrong'),
      () => Peer.open_local(`${name}-missing`, chain, 'test/trust'),
      () => Peer.create_local(name, chain, 'test/trust'),
    ]) {
      try { (await open()).free(); } catch { rejected++; }
    }
    const peer = await Peer.open_local(name, chain, 'test/trust');
    const value = { key: [...peer.public_key()], approved: peer.is_approved(Uint8Array.from(remote)), rejected };
    peer.free();
    return value;
  }, { ...options, remote: first.remote });
  assert.deepEqual(last, { key: first.key, approved: false, rejected: 3 });
  console.log('Chromium owned trust: exclusive owner, identity and approval restore, persisted revocation, fail-closed reopen');
}
