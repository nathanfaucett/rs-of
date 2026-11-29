# 10: Remove SQL direct-peer push synchronization

**What to build:** SQL exposes current history synchronization only. The legacy direct-peer push operation and its SQL consumers no longer accept or emit v1 push messages.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Legacy SQL push facades, exports, examples, fixtures, and positive legacy tests are removed.
- [ ] SQL consumers no longer expose a parallel direct-peer push operation.
- [ ] Shared push code required by the KV removal ticket remains until its consumers are removed.
- [ ] Current SQL history synchronization, subscriptions, and commit notifications still work.
- [ ] Affected Rust, WASM, browser, example, and dependent checks pass.
