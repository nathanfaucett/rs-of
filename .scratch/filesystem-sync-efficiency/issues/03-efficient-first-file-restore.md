# 03: Efficient first file restore

**What to build:** Measure first signed-in restore and explicit verification. Reduce session setup work if it dominates the measured restore cost. See the [spec](../spec.md).

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Use a large small-file corpus and the existing large-byte corpus. Record entries visited, sessions, bytes, time, and peak memory.
- [ ] If setup dominates, demonstrate a reduction with bounded work in flight and per-revision validation and acknowledgments. Otherwise record the measurements and leave the transport as is.
- [ ] Interrupt and retry a restore. Verify the actual bytes, the effect of partial completion, and the final completion signal. Keep the existing SDK call.
