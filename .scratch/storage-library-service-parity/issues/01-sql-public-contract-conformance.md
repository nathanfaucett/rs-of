# 01: SQL public contract conformance

**What to build:** Embedded and browser application callers can run SQL transactions, migrations, deadlines, snapshots, and structured errors through a public contract matrix that exposes no storage engine or browser adapter. See the [spec](../spec.md).

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

- [ ] Public SQL tests cover native memory, Redb, and browser IndexedDB behavior for transactions, snapshots, migrations, deadlines, and structured errors.
- [ ] The public contract reports unknown commit outcomes after deadline expiry or lost completion without implying rollback.
- [ ] Engine types, Redb handles, IndexedDB handles, and staging structures remain absent from public caller examples.
- [ ] A real public contract test passes for transaction rollback, stale mutation rejection, and migration rejection or clean reset behavior.
- [ ] Browser and native support limits are documented separately from implementation results.
