# 02: Demonstrate mutual-ACL SQL sync through the Chain SDK

**What to build:** Provide the first public Chain SDK slice: two ephemeral Peers with independent ACLs authenticate each other and exchange SQL history over a controlled transport only after mutual approval.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent
**Work status:** resolved

- [x] A caller can create a Chain UUID, an Endpoint key pair, an independent local ACL, and register a SQL database through the public Chain SDK.
- [x] Public and private Endpoint keys have distinct ownership; private keys never enter invitations, transport payloads, errors, or logs.
- [x] Two Peers with matching Chain UUIDs and mutual active ACL entries complete authenticated two-way SQL history exchange.
- [x] One-sided approval, an unknown key, a revoked key, a wrong Chain UUID, and a wrong application protocol are rejected before data-store metadata or history is exchanged.
- [x] Session authentication binds both public keys, both fresh nonces, the Chain UUID, application protocol, and transport session.
- [x] Deterministic initiator/responder selection and per-data-store serialization prevent incompatible simultaneous SQL sessions.
- [x] Independent offline edits on both Peers converge after a complete exchange, and a failed transport is replaced for the next attempt.
- [x] The demonstration runs without IdP, Management, Device, or Storage processes and uses only public SQL synchronization interfaces.

## Evidence and limits
- Integration verified all checks with the combined Chain SDK feature powerset, including the public-only invitation and explicit approval tests from ticket 04.

- The `of-chain-sdk` public contract tests use two ephemeral Peers and real in-memory SQL facades without Installation services. They verify offline convergence after a history transport failure and retry, exact store-ID matching, and rejection before store attachment for one-sided, unknown, and revoked peers, wrong Chain or application, channel-binding mismatch, and replayed proof.
- The lower Endpoint public key starts the exchange. An overlapping attempt is rejected, and revoke/reapprove cancels an older pending attempt without reviving it.
- The signing key has no export API and no debug output. Review confirmed that this slice sends only public keys and signatures and returns generic admission errors. Ticket 04 adds and tests public-only v1 invitations and explicit local approval; the private key remains local.
- Passed: six package tests under `cargo hack test -p of-chain-sdk --feature-powerset --all-targets`, package Clippy with `-D warnings`, package format check, and coverage-backed package CRAP (0 of 18 functions over threshold).
- Workspace format check failed on unchanged `tests/owner_composition_tests/create.rs` and `tests/owner_composition_tests/operation.rs`. Workspace tests, browser or WAN transport, durable trust, and revocation during an in-flight apply were not qualified.
- This slice exchanges history for already trusted registrations. It does not qualify validated vault restore, independent-vault merge, or guarded publication. No SQL persisted format or existing wire protocol changed. The direct protocol starts at v1 with no compatibility mode.
