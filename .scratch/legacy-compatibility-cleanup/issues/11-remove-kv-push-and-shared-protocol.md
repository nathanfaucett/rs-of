# 11: Remove KV push synchronization and the shared push protocol

**What to build:** KV exposes current history synchronization only. With SQL push consumers already removed, the shared v1 protocol, transports, and WASM compatibility aliases can be deleted completely.

**Blocked by:** 10 — Remove SQL direct-peer push synchronization

**Status:** ready-for-agent

- [ ] Legacy KV push facades, exports, examples, and positive compatibility tests are removed.
- [ ] The unused shared push protocol, transport, and WASM aliases are deleted.
- [ ] No SQL or KV consumer of the removed protocol remains.
- [ ] Current KV history, SQL history, subscriptions, and Storage synchronization still work.
- [ ] Affected Rust, WASM, browser, example, and dependent checks pass.
