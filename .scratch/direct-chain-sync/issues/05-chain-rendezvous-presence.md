# 05: Add Chain-room rendezvous and presence

**What to build:** Provide a small rendezvous service and client adapter that lets approved native Peers register under a Chain UUID, exchange connection setup information, and obtain expiring presence hints without giving the service data or authorization authority.

**Blocked by:** 04 — Persist ChainTrust and synchronize native Peers over Iroh.

**Status:** ready-for-agent

**Work status:** resolved

- [x] Registration requires a signed, expiring challenge bound to the Chain UUID and Endpoint public key.
- [x] Impersonated registrations, invalid signatures, replayed challenges, and malformed or oversized control messages are rejected.
- [x] Registrations expire without heartbeats, and presence is exposed only as a hint rather than proof of reachability or Chain membership.
- [x] The rendezvous adapter forwards bounded connection setup messages without accepting SQL, KV, filesystem, ACL, private-key, or vault payloads.
- [x] Peers can discover connection information and establish an authenticated Iroh session through the configured discovery and relay path.
- [x] An established synchronization session continues when rendezvous becomes unavailable.
- [x] Stale or absent positive presence does not prevent local commit, wake, focus, or explicit requests from attempting a connection.
- [x] Reconnect after rendezvous recovery creates a fresh authenticated transport and reconciles current history.
- [x] Relayed connectivity is tested, and rendezvous/relay metadata exposure is documented.

## Verification and shared seams

- Real HTTP tests cover challenge expiry, room and Endpoint binding, invalid and replayed proofs, rejected unknown fields and oversized requests, and presence expiry.
- Linux Iroh tests cover SQL discovery and recovery with newer history, a known address without presence, and an admitted filesystem session that completes after rendezvous stops. The forced relay-only run passed with a separate local Iroh relay 1.4.1 process and direct IP transports disabled. This is not WAN, NAT, or browser qualification.
- `heartbeat` and `resolve_rendezvous` are independent of data transport and local ACL ownership. Callers still schedule heartbeats and issue connection attempts. Password Manager keeps a single scheduling worker after explicit approval.
- New transient v1 HTTP wire only. No migration and no change to the existing native ChainTrust, SQL, KV, or filesystem wire contracts.
- The SDK feature powerset, strict Clippy, package format, diff check, and coverage-backed CRAP passed (146 production functions, none above threshold). The standalone service answered a malformed HTTP request with 400.

### Password Manager follow-up

- The production Chromium acceptance first reproduced the missing focus and local-commit retries, then passed with no rendezvous reply. It verifies explicit start and **Sync now**, focus and page wake, local commit, coalescing while a request is active, and no further attempts after revocation. The peer restore case verifies that received history does not trigger an immediate follow-up offer.
- The approved offerer can retry without a presence hint. The answerer checks for an offer immediately and still needs a valid offer to connect. In-flight exchanges are not interrupted; one pending pass runs afterwards. Polling remains the fallback, including for a peer that has not offered yet. No storage format, protocol, native behavior, or consent change.
