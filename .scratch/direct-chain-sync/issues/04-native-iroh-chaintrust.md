# 04: Persist ChainTrust and synchronize native Peers over Iroh

**What to build:** Let two native application processes persist their Endpoint identities and independent Chain ACLs, approve one another, and synchronize SQL over real Iroh transport without application authority servers.

**Blocked by:** 02 — Demonstrate mutual-ACL SQL sync through the Chain SDK.

**Status:** ready-for-agent

- [ ] Each native process durably stores its Chain UUID, local Endpoint identity, private-key reference, and independent ACL using the existing platform key-storage approach.
- [ ] Restart restores the same Endpoint identity and ACL without contacting a Service Node.
- [ ] The local ACL drives the Iroh connection allowlist and direct stream admission.
- [ ] Mutual Peers establish authenticated Iroh sessions and synchronize SQL through the public Chain SDK.
- [ ] Offline edits on both processes converge after reconnection, and committed local work survives restart.
- [ ] Revoking or deactivating a Peer updates the allowlist and fences later send, receive, and apply work on existing connections.
- [ ] Restoring trust state with a different Endpoint key does not restore access until every desired Peer approves the new key.
- [ ] Tests exercise real native process transport and explicitly record discovery, relay, and platform qualification limits.
- [ ] No IdP, Management, Device, Storage, Installation Resource, or Storage Selection dependency is introduced.
