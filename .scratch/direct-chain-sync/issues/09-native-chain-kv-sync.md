# 09: Register KV databases for direct Chain sync

**What to build:** Let application developers register KV databases with the Chain SDK and reconcile native Peers through the same mutual-admission and transport lifecycle already demonstrated for SQL.

**Blocked by:** 04 — Persist ChainTrust and synchronize native Peers over Iroh.

**Status:** ready-for-agent

- [x] A caller can register a KV database with an exact Chain UUID, application protocol, stable data-store ID, kind, and protocol version.
- [x] An authorized Peer can introduce a supported KV database absent locally without a Storage Resource catalog.
- [x] Native Peers exchange values, generations, updates, tombstones, and deletions through the public KV history facade.
- [ ] Wrong kinds, IDs, namespaces, and protocol versions are rejected before KV inventory or history exchange.
- [x] Deterministic roles and per-data-store gates prevent incompatible simultaneous KV sessions.
- [x] Offline writes and deletions converge after reconnect, and repeated reconciliation produces no duplicate visible state.
- [ ] Restart retains local history and independent ACL state, and active-session revocation fences later KV operations.
- [ ] Frame, inventory, session, and queued-work bounds are enforced, and failed transports are closed before retry.
- [x] No Storage SQL WebSocket or alternate KV persistence protocol is reused as a substitute.

## Evidence and limits

- Integration basis: `0caee701`, the issue 04 integration merge. Native KV adds its own ALPN and TLS exporter label and uses `ofdb_kv::Database::exchange_history`. No changes to persisted ChainTrust, redb data, or the existing SQL wire format; no migration or fallback.
- Linux loopback tests use public Chain and KV facades. The separate-process test uses real Iroh, persistent KV files, and isolated GNOME Secret Service. It checks first introduction, one-sided denial, offline changes, delete and recreate, repeated convergence, restart, and independent ACLs. Relays, discovery, WAN, and other platforms were not tested.
- Live Iroh tests check exact ID and namespace rejection, role selection, overlapping work, revocation during attachment, and retry with a fresh connection. Wrong-kind/version wire probes, revocation during a KV history apply, and saturation of all byte, inventory, and pending-work bounds remain unqualified. A batch past its final apply check can finish.
- Shared changes for issues 05/10/13: native `runtime.rs` selects the protocol but retains the SQL ALPN and session lifecycle; `wire.rs` selects exporter and bounds by protocol; `trust.rs` initializes KV registration state without a new trust record field. The native process harness dispatches to the KV scenario. The registration and history adapter live in `kv.rs`; the only KV facade change is exporting its existing history version.
