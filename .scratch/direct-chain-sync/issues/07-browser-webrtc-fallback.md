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
