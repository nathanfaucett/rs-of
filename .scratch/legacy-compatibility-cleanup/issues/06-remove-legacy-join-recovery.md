# 06: Remove legacy Join POST journal recovery

**What to build:** Join accepts only current signed-pairing journal states. Obsolete POST-flow journals cannot recover through owner reads or alternate authorization behavior.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] The obsolete requesting phase and its recovery branches are removed.
- [x] An obsolete journal is rejected without remote pairing writes or local evidence destruction.
- [x] Current prepared, dispatching, pending, approval, and approved transitions still work.
- [x] Exact current pairing retries and real-backend Join recovery tests pass.

## Comments

Resolved. Obsolete Join journals fail before remote writes without changing local evidence. Join admission 5 tests and real interrupted-pairing/retry/restart fixture passed. The separate revocation 204/403 failure remains recorded.
