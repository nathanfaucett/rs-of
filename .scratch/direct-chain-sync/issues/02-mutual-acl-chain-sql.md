# 02: Demonstrate mutual-ACL SQL sync through the Chain SDK

**What to build:** Provide the first public Chain SDK slice: two ephemeral Peers with independent ACLs authenticate each other and exchange SQL history over a controlled transport only after mutual approval.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] A caller can create a Chain UUID, an Endpoint key pair, an independent local ACL, and register a SQL database through the public Chain SDK.
- [ ] Public and private Endpoint keys have distinct ownership; private keys never enter invitations, transport payloads, errors, or logs.
- [ ] Two Peers with matching Chain UUIDs and mutual active ACL entries complete authenticated two-way SQL history exchange.
- [ ] One-sided approval, an unknown key, a revoked key, a wrong Chain UUID, and a wrong application protocol are rejected before data-store metadata or history is exchanged.
- [ ] Session authentication binds both public keys, both fresh nonces, the Chain UUID, application protocol, and transport session.
- [ ] Deterministic initiator/responder selection and per-data-store serialization prevent incompatible simultaneous SQL sessions.
- [ ] Independent offline edits on both Peers converge after a complete exchange, and a failed transport is replaced for the next attempt.
- [ ] The demonstration runs without IdP, Management, Device, or Storage processes and uses only public SQL synchronization interfaces.
