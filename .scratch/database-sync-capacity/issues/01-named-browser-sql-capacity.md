# 01: Named browser SQL capacity

**What to build:** Give Password Manager developers practical sync limits for long-lived vaults. Make a focused fix if measured cost blocks the reference workflow and the existing guarantees can be preserved. See the [spec](../spec.md).

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Measure cold restore, an unchanged round, one edit after substantial retained history, and independent offline edits. Include tombstones and report retained bytes, wire bytes, stage size, peak memory, and time.
- [ ] Measure near and beyond supported limits. Verify that local data stays usable and that errors identify the limit hit.
- [ ] For any focused fix, show lower cost in the same workload. Verify staged app validation, compare publication, exact receipt recovery, and restore after reconnect. Document measured limits and scope larger work from evidence.
