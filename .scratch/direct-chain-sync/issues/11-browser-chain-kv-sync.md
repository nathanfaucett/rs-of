# 11: Qualify browser KV direct sync

**What to build:** Extend the selected browser transport and Chain SDK so browser and native KV Replicas converge through the canonical browser KV facade.

**Blocked by:** 09 — Register KV databases for direct Chain sync; the selected browser path from 06 — Qualify the Iroh WASM browser candidate or 07 — Implement the WebRTC browser fallback.

**Status:** ready-for-agent

**Work status:** resolved

The tested path uses WebRTC. [Ticket 07](07-browser-webrtc-fallback.md) closed the transport selection gate; the browser feature remains opt-in.

- [x] Browser clients can open persistent KV databases and register them through the public Chain SDK.
- [x] Browser and native Peers complete mutual authenticated admission before KV inventory or history exchange.
- [x] Offline values, generations, updates, and deletions converge through the same canonical KV protocol used by native Peers.
- [x] Browser restart retains KV history, Endpoint identity, and ACL state.
- [x] Frame and queued-byte bounds, pending receives, cancellation, and close behavior are enforced in the browser adapter.
- [x] Active-session revocation and one-sided ACL removal stop later KV work while retaining already applied local state.
- [x] Real browser-native acceptance runs through the selected production transport rather than only MessageChannel or loopback test doubles.
- [x] The tested browser and relay configuration is recorded without broader browser or mobile support claims.

## Qualification

- Linux x86-64, headless Chromium `159.0.8154.6`, Playwright `1.65.0`, and native Rust `webrtc` `0.14.0`. Both offerer roles passed direct ICE and relay-only ICE using local UDP coturn `4.6.1` on loopback. Both sides had to advertise relay candidates in the relay runs.
- The test uses persistent IndexedDB and redb through the public KV facades. It checks an exact 96 KiB value, delete and recreate, offline updates and deletion, profile and process restart, one-sided denial, wrong store ID, and revocation at the authenticated attachment. Revocation closes the pending receive and retains committed local data. A batch that has passed its final apply check can still finish.
- The fixture passes SDP out of band and uses the real SDP-bound WebRTC transport. It does not qualify rendezvous deployment for KV, WAN traversal, other browser engines, or mobile. No default transport or Storage fallback was added.
- The opt-in WASM build reserves a 4 MiB stack. A debug KV import also overflowed the default WASM stack without WebRTC; the larger stack fixed the public KV reproducer and the live acceptance case.

## Comments

Resolved on the recorded browser/native direct and local UDP TURN runs above.
SDP is out of band; no rendezvous, WAN, or additional platform qualification.
