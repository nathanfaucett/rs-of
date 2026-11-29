# 06: Remove legacy Join POST journal recovery

**What to build:** Join accepts only current signed-pairing journal states. Obsolete POST-flow journals cannot recover through owner reads or alternate authorization behavior.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] The obsolete requesting phase and its recovery branches are removed.
- [ ] An obsolete journal is rejected without remote pairing writes or local evidence destruction.
- [ ] Current prepared, dispatching, pending, approval, and approved transitions still work.
- [ ] Exact current pairing retries and real-backend Join recovery tests pass.
