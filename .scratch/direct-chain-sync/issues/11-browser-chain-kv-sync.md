# 11: Qualify browser KV direct sync

**What to build:** Extend the selected browser transport and Chain SDK so browser and native KV Replicas converge through the canonical browser KV facade.

**Blocked by:** 09 — Register KV databases for direct Chain sync; the selected browser path from 06 — Qualify the Iroh WASM browser candidate or 07 — Implement the WebRTC browser fallback.

**Status:** ready-for-agent

- [ ] Browser clients can open persistent KV databases and register them through the public Chain SDK.
- [ ] Browser and native Peers complete mutual authenticated admission before KV inventory or history exchange.
- [ ] Offline values, generations, updates, and deletions converge through the same canonical KV protocol used by native Peers.
- [ ] Browser restart retains KV history, Endpoint identity, and ACL state.
- [ ] Frame and queued-byte bounds, pending receives, cancellation, and close behavior are enforced in the browser adapter.
- [ ] Active-session revocation and one-sided ACL removal stop later KV work while retaining already applied local state.
- [ ] Real browser-native acceptance runs through the selected production transport rather than only MessageChannel or loopback test doubles.
- [ ] The tested browser and relay configuration is recorded without broader browser or mobile support claims.
