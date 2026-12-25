# 04: KV public contract conformance

**What to build:** Embedded and browser application callers can use KV values, expiry, tombstones, generations, transactions, and structured errors through a public contract matrix that exposes no Redb or IndexedDB implementation. See the [spec](../spec.md).

**Blocked by:** 01: SQL public contract conformance.

**Status:** ready-for-agent

- [ ] Public KV tests cover native memory, Redb, and browser IndexedDB behavior for reads, scans, expiry, transactions, tombstones, and generations.
- [ ] Stale transactions, failed commits, deadline expiry, and browser issued commits have explicit public outcomes.
- [ ] Engine types, storage tables, B-trees, and browser store handles remain absent from public caller examples.
- [ ] A real public contract test passes for transaction commit, rollback, delete recreation, expiry, and structured errors.
- [ ] Browser cross-tab and cross-worker limitations are documented without false local notification claims.
