# 03: Support validated direct SQL restore and independent-history merge

**What to build:** Extend the direct SQL slice so a Peer can restore a missing database and merge independently created histories through the existing validated SQL replica workflow without server-only behavior being faked.

**Blocked by:** 02 — Demonstrate mutual-ACL SQL sync through the Chain SDK.

**Status:** ready-for-agent

**Work status:** resolved

- [x] An authorized Peer can introduce a supported database that has no local retained history, and the destination restores it through the validated replica workflow.
- [x] Two independently created histories merge using the caller-supplied record policy and application validation before local publication.
- [x] The direct adapter supplies real pinned snapshot revisions and guarded publication outcomes required by the existing SQL facade.
- [x] Uncertain direct publication can be checked or resolved to a real terminal outcome without synthetic receipts or inferring success from transport completion.
- [x] Validation failure, a changed destination, a reused operation identity, or an obsolete session publishes nothing.
- [x] Restart and retry recover pending outcomes and then continue with fresh validated state.
- [x] An established validated binding can use routine direct SQL history exchange under the same trust assumptions as the current replica workflow.
- [x] Existing SQL replica, initial-merge, publication-recovery, and Password Manager vault-format tests remain valid through public interfaces.

## Evidence and limits

- Integration basis: `direct-chain-sync` at `eb85686b`, including tickets 01 and 02. Ticket 04 transport and key storage are not part of this change.
- Native Linux tests use dedicated Redb databases, mutual Chain admission, and controlled ordered channels. They cover pristine restore in both directions, independent migration-history merge, pinned revision mismatch, validation rejection, a changed destination, reused operation IDs, revocation and reapproval, and routine exchange after binding.
- The lost-response test drops both Peers, reopens the databases, and recreates the Peers with the same identities. The responder resolves its actual transaction receipt before retry stages fresh history. A separate test resolves an abandoned stale operation to durable cancellation. The restart fixture retains keys in memory; it does not qualify platform key storage or a real process crash.
- Passed: Chain feature powerset (14 tests with native replicas, 6 without), 14 SQL initial-merge tests, strict focused Clippy, package formatting, and Chain coverage-backed CRAP (0 of 42 production functions over threshold). Chromium SQL passed 77 tests; Password Manager initial-merge and account-key passed 13; Storage sync client passed 72, including publication and recovery contract tests.
- Workspace format check reports existing differences in `tests/owner_composition_tests/create.rs` and `tests/owner_composition_tests/operation.rs`. Full frontend preparation timed out after building SQL WASM and before finishing all packages; the listed focused suites ran. No full workspace, real Iroh, browser direct-sync, or platform restart qualification.
- The validated attachment is distinct from trusted history exchange. The native tag and receipt state are local-only. No migration, fallback, or change to the existing SQL history wire is required. Commits are guarded per destination, not atomic across both Peers.

## Comments

Review-fix log `replica-final.log` at `1f83f75b` records 10 passing Chain
replica tests, including exact receipts, stale operation denial, revocation
fencing, and fresh staging after a lost receipt. `sql-validated.log` records 18
passing native facade tests and one ignored test. The current validated wire
attachment and journal payload are v2; earlier development versions are not
supported. This does not qualify native validated SQL over Iroh.
