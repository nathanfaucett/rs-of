# 04: Persist ChainTrust and synchronize native Peers over Iroh

**What to build:** Let two native application processes persist their Endpoint identities and independent Chain ACLs, approve one another, and synchronize SQL over real Iroh transport without application authority servers.

**Blocked by:** 02 — Demonstrate mutual-ACL SQL sync through the Chain SDK.

**Status:** ready-for-agent

- [x] Each native process durably stores its Chain UUID, local Endpoint identity, private-key reference, and independent ACL using the existing platform key-storage approach.
- [x] Restart restores the same Endpoint identity and ACL without contacting a Service Node.
- [x] The local ACL drives the Iroh connection allowlist and direct stream admission.
- [x] Mutual Peers establish authenticated Iroh sessions and synchronize SQL through the public Chain SDK.
- [x] Offline edits on both processes converge after reconnection, and committed local work survives restart.
- [ ] Revoking or deactivating a Peer updates the allowlist and fences later send, receive, and apply work on existing connections.
- [x] Restoring trust state with a different Endpoint key does not restore access until every desired Peer approves the new key.
- [x] Tests exercise real native process transport and explicitly record discovery, relay, and platform qualification limits.
- [x] No IdP, Management, Device, Storage, Installation Resource, or Storage Selection dependency is introduced.

## Evidence and limits

- Integration basis: `eb85686b`, which includes ticket 02. The native adapter feeds one bounded Iroh stream and its TLS exporter into the shared Chain SDK admission and routine SQL session. Ticket 03 still owns application-validated restore, merge, and publication.
- The Linux multiprocess test used separate Peers, persistent SQL files, an isolated GNOME Secret Service credential store, explicit IPv4 loopback addresses, and no Installation services. It verified restart, independent offline commits, convergence, and mandatory reapproval after key recovery. Relays and address discovery were disabled; WAN, NAT traversal, and other platforms were not tested.
- The native contract tests verified one-sided denial before history and closure of an open Iroh connection on revocation before Chain admission. The send/receive and SQL pre-apply guards are wired; revocation at those boundaries during a live SQL apply was not tested. The combined revocation acceptance remains open.
- The `native` feature depends on the generic `key` credential-store library, not IdP, Management, Device, or Storage. ChainTrust v1 starts fresh; no Installation state or SQL format is migrated. The native ALPN starts at v1 with no downgrade.
- Public-only invitation encoding and explicit local approval complete the outstanding key-ownership acceptance in ticket 02.
- The Chain SDK feature powerset, focused Clippy, package format, diff check, and coverage-backed CRAP passed (75 functions, none above threshold). Workspace format check still reports unrelated changes in `tests/owner_composition_tests/create.rs` and `tests/owner_composition_tests/operation.rs`.
