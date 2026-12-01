# 10: Remove SQL direct-peer push synchronization

**What to build:** SQL exposes current history synchronization only. The legacy direct-peer push operation and its SQL consumers no longer accept or emit v1 push messages.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] Legacy SQL push facades, exports, examples, fixtures, and positive legacy tests are removed.
- [x] SQL consumers no longer expose a parallel direct-peer push operation.
- [x] Shared push code required by the KV removal ticket remains until its consumers are removed.
- [x] Current SQL history synchronization, subscriptions, and commit notifications still work.
- [x] Affected Rust, WASM, browser, example, and dependent checks pass.

## Comments

Resolved. SQL direct-peer push is removed; SQL history v7 and commit notifications remain. SQL package build and 71 browser tests, example tests, Rust history tests, and focused Clippy passed.
