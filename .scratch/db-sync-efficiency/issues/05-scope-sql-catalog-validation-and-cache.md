# 05: Scope SQL catalog validation and key snapshot cache by digest

**What to build:** SQL history apply avoids scanning all four catalog tables on every data batch and caches catalog snapshots by compact digest or revision instead of copying and comparing full raw table byte vectors. See the [spec](../spec.md).

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent
**Work status:** resolved

- [x] After manifest catalog entries are validated in a session, data-only batches skip full scans of all four catalog tables.
- [x] Catalog validation checks only affected tables, indices, and their direct dependencies whenever possible while still rejecting incomplete or invalid catalog definitions atomically.
- [x] `CatalogSnapshots` keys cached entries by content digest or transaction revision rather than storing and comparing full raw key/value byte vectors.
- [x] Regression tests confirm reduced catalog scan counts on multi-batch data applies, preserved rejection of malformed/incomplete catalogs, and correct cache invalidation on catalog updates.
