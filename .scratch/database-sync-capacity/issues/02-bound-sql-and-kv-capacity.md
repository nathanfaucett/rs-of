# 02: Bound SQL and KV capacity

**What to build:** Give service developers reproducible cost and capacity evidence for bound SQL and KV sessions using the public facades. See the [spec](../spec.md).

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Measure SQL and KV separately for initial exchange, unchanged data, one edit after history growth, and independent offline edits. Include tombstones, retained and wire bytes, peak memory, time, and stage size where used.
- [ ] Use public session and native Storage tests. Exercise stores near and beyond the supported bound. Record the failed limit and verify continued local use and successful reconciliation after reconnect where within limits.
- [ ] Publish how to reproduce the results and what the tested limits cover. Reuse the existing limit and publication checks.
