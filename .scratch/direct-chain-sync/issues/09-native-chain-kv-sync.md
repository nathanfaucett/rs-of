# 09: Register KV databases for direct Chain sync

**What to build:** Let application developers register KV databases with the Chain SDK and reconcile native Peers through the same mutual-admission and transport lifecycle already demonstrated for SQL.

**Blocked by:** 04 — Persist ChainTrust and synchronize native Peers over Iroh.

**Status:** ready-for-agent

- [ ] A caller can register a KV database with an exact Chain UUID, application protocol, stable data-store ID, kind, and protocol version.
- [ ] An authorized Peer can introduce a supported KV database absent locally without a Storage Resource catalog.
- [ ] Native Peers exchange values, generations, updates, tombstones, and deletions through the public KV history facade.
- [ ] Wrong kinds, IDs, namespaces, and protocol versions are rejected before KV inventory or history exchange.
- [ ] Deterministic roles and per-data-store gates prevent incompatible simultaneous KV sessions.
- [ ] Offline writes and deletions converge after reconnect, and repeated reconciliation produces no duplicate visible state.
- [ ] Restart retains local history and independent ACL state, and active-session revocation fences later KV operations.
- [ ] Frame, inventory, session, and queued-work bounds are enforced, and failed transports are closed before retry.
- [ ] No Storage SQL WebSocket or alternate KV persistence protocol is reused as a substitute.
