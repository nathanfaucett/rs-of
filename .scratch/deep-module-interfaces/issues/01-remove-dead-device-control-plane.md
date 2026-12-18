# 01: Remove dead Device control-plane operations

**What to build:** Device exposes only supported control-plane operations. The unused Storage Resource validation path and duplicate read-only endpoint lookup are removed without changing approved Device identity behavior.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

**Work status:** resolved

**Scope:** Delete the dead public operations, their implementation-only dependencies, obsolete tests, and stale documentation. Keep the supported endpoint identity and Device approval paths unchanged.

**Non-goals:** Do not redesign Device approval, Management permission evaluation, Storage Resource access, or any wire contract.

**Current evidence or qualification limits:** Static call-site review found no in-repo callers for either removed operation. No runtime evidence is required to prove absence, but supported Device behavior must remain covered by existing tests.

- [x] The unused Storage Resource validation operation is no longer public or implemented.
- [x] The duplicate read-only endpoint lookup is removed without an alias or compatibility shim.
- [x] Supported endpoint lookup returns the same identity and denial behavior.
- [x] Focused Device service and Device server tests pass.
- [x] No documentation or export refers to the deleted operations.

## Comments

The Rust interfaces were removed without aliases. The supported lookup bodies, HTTP contract, persisted data formats, and sync wire protocols are unchanged. This cleanup supports [M3](../../../docs/goal.md#m3--two-device-offline-use-and-administration) without changing its qualification.
