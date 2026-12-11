# 14: Complete multi-peer security behavior and support documentation

**What to build:** Close the direct Chain feature with explicit multi-peer semantics, final security checks, current domain documentation, and qualification records that distinguish implemented behavior from tested support.

**Blocked by:** 08 — Add direct encrypted-vault sync to Password Manager; 11 — Qualify browser KV direct sync; 12 — Qualify browser filesystem direct sync; 13 — Add optional Service Node ChainTrust backup and restore.

**Status:** ready-for-agent

- [x] Tests demonstrate that independent ACLs can authorize A–B and B–C while denying a direct A–C session.
- [x] Tests demonstrate that A's CRDT history can nevertheless reach C through B when all three share the same Chain and data stores.
- [x] Separate Chain UUIDs prevent that indirect data path, and documentation tells Users when separate Chains are required.
- [x] One-sided revocation, stale offline ACLs, existing connections, and later learned denial have explicit behavior without global-revocation or remote-erasure claims.
- [ ] Final threat review covers malicious rendezvous, malicious relays, replay, key substitution, compromised approved Peers, browser key storage, rollback, metadata exposure, and indirect dissemination.
- [ ] Logs and public errors are checked for private keys, signatures, tokens, vault secrets, plaintext, ciphertext payloads, and detailed remote ACL failures.
- [x] Proposed Chain and ChainTrust vocabulary is reconciled with current Installation, Device, Endpoint, Resource, Replica, and Selection definitions without silently changing current behavior.
- [ ] Password Manager documentation explicitly replaces its former prohibition with the accepted single-coordinator direct/Storage model and records that no automatic fallback or catalog bridge exists.
- [ ] Current support names the selected browser transport, tested browsers, native platforms, relay paths, filesystem content behavior, and backup limits; unrun platforms remain unqualified.
- [ ] Milestone documentation states that direct Chain evidence does not by itself complete the existing Installation-based M3 workflow.
- [ ] Final focused, package, real-browser, native process, and required filesystem checks are run, with every failure and qualification limit recorded.
- [ ] Obsolete experimental direct-sync code and documentation are removed rather than retained as parallel legacy guidance.

## Comments

Independent groundwork uses public Chain SDK sessions over a controlled channel
and checks the resulting SQL rows. It covers pairwise denial, onward history,
separate Chains with separate local stores, and later denial after one-sided
revocation. The SDK contract describes existing-session behavior. This does not
qualify a transport, platform, or product workflow. Final review, qualification,
and product documentation remain pending.
