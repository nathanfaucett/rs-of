# 05: Add Chain-room rendezvous and presence

**What to build:** Provide a small rendezvous service and client adapter that lets approved native Peers register under a Chain UUID, exchange connection setup information, and obtain expiring presence hints without giving the service data or authorization authority.

**Blocked by:** 04 — Persist ChainTrust and synchronize native Peers over Iroh.

**Status:** ready-for-agent

- [ ] Registration requires a signed, expiring challenge bound to the Chain UUID and Endpoint public key.
- [ ] Impersonated registrations, invalid signatures, replayed challenges, and malformed or oversized control messages are rejected.
- [ ] Registrations expire without heartbeats, and presence is exposed only as a hint rather than proof of reachability or Chain membership.
- [ ] The rendezvous adapter forwards bounded connection setup messages without accepting SQL, KV, filesystem, ACL, private-key, or vault payloads.
- [ ] Peers can discover connection information and establish an authenticated Iroh session through the configured discovery and relay path.
- [ ] An established synchronization session continues when rendezvous becomes unavailable.
- [ ] Stale or absent positive presence does not prevent local commit, wake, focus, or explicit requests from attempting a connection.
- [ ] Reconnect after rendezvous recovery creates a fresh authenticated transport and reconciles current history.
- [ ] Relayed connectivity is tested, and rendezvous/relay metadata exposure is documented.
