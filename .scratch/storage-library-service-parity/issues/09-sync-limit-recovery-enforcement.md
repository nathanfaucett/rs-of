# 09: Synchronization limit and recovery enforcement

**What to build:** Public SQL, KV, and filesystem synchronization rejects oversized or malformed work, preserves earlier committed batches, and makes uncertain publication outcomes explicit. See the [spec](../spec.md).

**Blocked by:** 01: SQL public contract conformance; 04: KV public contract conformance; 06: Filesystem content adapter seam.

**Status:** ready-for-agent

- [ ] Public session tests enforce frame, item, cumulative session, decoded memory, apply batch, and deadline limits.
- [ ] Transports bound incoming reads before session buffering and propagate cancellation or policy invalidation checks.
- [ ] An interrupted session retains earlier committed SQL, KV, and filesystem batches and reconciles correctly on retry.
- [ ] Lost commit responses and deadline expiry remain unknown until an exact publication receipt or durable resolution proves an outcome.
- [ ] Duplicate, changed-tuple, and delayed operations cannot create a second publication or change a canceled outcome.
