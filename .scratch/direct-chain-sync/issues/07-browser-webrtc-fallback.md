# 07: Implement the WebRTC browser fallback, if selected

**What to build:** If the Iroh WASM candidate fails its selection gate, provide the single default browser transport with authenticated WebRTC DataChannels and use the existing Chain rendezvous path for SDP and ICE exchange.

**Blocked by:** 06 — Qualify the Iroh WASM browser candidate, only when that candidate is rejected.

**Status:** ready-for-agent

- [ ] Rendezvous carries bounded SDP offers, answers, and ICE candidates using glare-safe negotiation without carrying application history or ACL state.
- [x] Signed session authentication binds both Endpoint public keys, the Chain UUID, fresh nonces, and the DTLS/SDP transcript before application data exchange.
- [ ] A signaling intermediary cannot substitute an unapproved Endpoint key or replay an old acceptance.
- [x] Reliable ordered DataChannels adapt the same canonical SQL history frames used by other transports.
- [x] Fragmentation, reassembly, message-size checks, queued-byte limits, and backpressure prevent unbounded browser memory use.
- [ ] Deterministic SQL roles and per-data-store session gates survive simultaneous offers and reconnects.
- [ ] Browser-native SQL restore and offline merge pass the same external acceptance suite used for the Iroh WASM candidate.
- [ ] TURN-only connectivity, rendezvous loss during an established session, restart, and active-session revocation have explicit passing evidence.
- [ ] Iroh WASM is not retained as a second production browser synchronization stack after WebRTC selection.

## Increment: signaling only

The existing rendezvous router now has `POST /chain-rendezvous/webrtc/v1`.
The lower Endpoint key offers and the higher key answers. Each attempt has a
random UUID and a single bounded SDP pair. ICE is non-trickle: a caller gathers
candidates before it publishes. An overlapping offer cannot replace a live one.
The attempt expires after the configured presence TTL or 30 seconds, whichever
is shorter. Expiry permits a fresh attempt without any persisted state.

Writes reuse the one-use challenge from `/chain-rendezvous/v1`. The signature
covers the Chain UUID, writer and recipient keys, challenge, attempt UUID,
message kind, and exact UTF-8 SDP. This verifies writes at an honest service;
it does **not** bind a DTLS connection to a Chain Endpoint or make the service an
admission authority. Lookup returns a public, untrusted setup hint. The route is
additive: existing Iroh control messages and SQL wire/storage formats are not
changed. No migration, new runtime dependency, or default browser adapter.

### Evidence

- HTTP TDD: the new route first returned `404` in the test. The expiry check
  also failed before the route used the configured TTL cap. The final test
  covers conflicting offers, wrong role or signer, altered SDP, replay, size,
  room separation, attempt matching, expiry, and reopening a slot.
- Linux x86-64, headless Chrome for Testing `158.0.8127.18`, Playwright
  `1.65.0`, native aiortc `1.17.2`, and the Rust `chain-rendezvous` server:
  both peers opened an ordered DataChannel after exchanging their exact SDP
  via the route. The direct control selected `prflx/host`. With local coturn
  `4.6.1`, Chromium's ICE policy set to relay, and the native SDP restricted to
  relay candidates, Chromium reported the selected ICE pair as `relay/relay`.
  The test orchestrator signs and posts setup messages on behalf of both peers.
  Neither peer sends application data. This is local negotiation evidence only,
  not Chain SQL, WAN, NAT, mobile, or browser support qualification.

To reproduce the probe, install the pinned Playwright and aiortc test tools in
an isolated environment and run:

```sh
cargo build --locked -p of-chain-sdk --features native --bin chain-rendezvous
target/debug/chain-rendezvous 127.0.0.1:8080
# In another terminal:
node net/chain-sdk/tests/webrtc-signaling/run.mjs <playwright-index.mjs> <chromium-binary> <aiortc-python> http://127.0.0.1:8080/
```

For the relay-only variant, set `CHAIN_TEST_TURN` to an RTC ICE server JSON
object with `urls` (a `turn:` URL), `username`, and `credential`. The local
fixture used UDP and a loopback coturn instance that permitted loopback peer
addresses. Do not enable loopback peers on a public TURN server.

## Increment: authenticated browser/native SQL

The optional browser and native WebRTC adapters now use the public
`ChainPeer::synchronize` seam. The same signed admission binds both Endpoint
keys, Chain and application protocol, fresh nonces, and the transport binding.
The binding hashes the installed offer/answer DTLS certificate fingerprints
and ICE credentials in offerer/answerer order. WebRTC verifies the certificate
fingerprints. The adapters do not use the room ID or trust signing assertions
from rendezvous. The existing Chain ACL and store attachment checks gate
canonical SQL exchange. No SQL or persisted-data format changed. WebRTC adds
its own framing and finish messages and is not enabled by default.

### Evidence

- The public adapter test first failed because the feature did not exist. It
  now checks 1 MiB frame round-trip and invalid length/fragment rejection. A
  changed SDP fingerprint denies both mutually approved Peers at the public
  Chain SQL seam. The existing SQL suite also checks replay and session gating.
- The first external SQL restore failed after successful admission and store
  attachment: the native Peer closed before Chromium received the last queued
  SQL frame. The adapters now exchange finish markers inside the Chain deadline
  and hold the per-store gate until finish.
- Linux x86-64 Chromium `158.0.8127.18`, Playwright `1.65.0`, Rust `webrtc`
  `0.14.0`, and local coturn `4.6.1`: the same test passed direct and with both
  ICE stacks set to relay-only and both SDPs required to list relay candidates.
  One-sided approval failed and the native database acquired no test table.
  Mutual approval restored the database, including an exact 96 KiB SQL value,
  to native redb. A browser page reload and native process restart reused the
  caller-supplied keys and reapplied independent approvals. Offline insertion
  on both sides and browser deletion converged in IndexedDB and redb. Each run
  stopped rendezvous after SDP exchange and before invoking browser sync.

```sh
wasm-pack build db/wasm --target web --dev --out-dir ../../.tmp/webrtc-wasm -- --locked --features chain-webrtc
cargo build --locked -p of-chain-sdk --features native --bin chain-rendezvous
cargo test --locked -p of-chain-sdk --features native,webrtc-native --test webrtc --no-run
node net/chain-sdk/tests/webrtc-sql/run.mjs <playwright-index.mjs> <chromium-binary> .tmp/webrtc-wasm <webrtc-test-executable> target/debug/chain-rendezvous
```

Use the executable path printed by Cargo. For TURN, supply `CHAIN_TEST_TURN`
as in the signaling probe. The fixture uses the actual Endpoint keys for
rendezvous publication, but drives signaling outside the SDK. The test uses
one browser offerer and one native answerer.

### Remaining qualification

- No app-owned protected browser identity and ACL store or production
  rendezvous orchestration. The optional wrapper accepts a protected seed,
  keeps ACL state in memory, and does not choose a database or trust a Peer.
- No real-browser/native evidence for native offerer, concurrent attempts,
  live active-session revocation, or a hostile intermediary relaying two live
  DTLS sessions. The public transport test changes the SDP binding and the
  existing Chain suite covers replay; neither substitutes for the live tests.
- Rendezvous shutdown was verified after signaling, not injected mid-session.
  Relay-only evidence is local UDP; no WAN, NAT, mobile, or other browser claim.
- No external dependency prevented the tested path. The incomplete acceptance
  gate still prevents selecting a default browser transport.
