# 07: Implement the WebRTC browser fallback, if selected

**What to build:** If the Iroh WASM candidate fails its selection gate, provide the single default browser transport with authenticated WebRTC DataChannels and use the existing Chain rendezvous path for SDP and ICE exchange.

**Blocked by:** 06 — Qualify the Iroh WASM browser candidate, only when that candidate is rejected.

**Status:** ready-for-agent

- [ ] Rendezvous carries bounded SDP offers, answers, and ICE candidates using glare-safe negotiation without carrying application history or ACL state.
- [ ] Signed session authentication binds both Endpoint public keys, the Chain UUID, fresh nonces, and the DTLS/SDP transcript before application data exchange.
- [ ] A signaling intermediary cannot substitute an unapproved Endpoint key or replay an old acceptance.
- [ ] Reliable ordered DataChannels adapt the same canonical SQL history frames used by other transports.
- [ ] Fragmentation, reassembly, message-size checks, queued-byte limits, and backpressure prevent unbounded browser memory use.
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

### Remaining gate blockers

1. Implement production browser and native WebRTC peers, including browser
   Endpoint identity and independent ACL persistence, and signaling lifecycle.
2. Derive `ChainTransport::channel_binding` from the actual negotiated DTLS/SDP
   context on each endpoint. Run existing mutual Chain admission before any
   store attachment or history. Prove substitution and replay fail against a
   malicious signaling intermediary, not just the honest-service write checks.
3. Implement a single-use, ordered, bounded DataChannel adapter: fragmentation,
   reassembly, frame and queue limits, backpressure, cancellation, and close.
   Pass it to existing Chain SQL admission and reconciliation; do not fork SQL
   history. Verify per-store session exclusion and reconnect.
4. Run browser/native SQL restore and offline merge/delete with persistent
   identity, ACL and SQL state. Repeat with TURN-only, rendezvous loss during
   an admitted session, restart, and active revocation. Do not select a default
   browser transport until these checks pass.
