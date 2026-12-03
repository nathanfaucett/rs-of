# 02: List filesystems in the Storage inventory

Status: ready-for-agent
Work status: resolved

**What to build:** An authorized Management administrator can see the live filesystems that Storage knows about for the selected User and Application in the same view as SQL databases.

**Blocked by:** [01: View SQL database inventory](01-sql-inventory.md)

- [x] The Storage inventory returns filesystem name, ID, and type from the authoritative catalog. Apply the same permission, namespace filters, and pagination as for SQL. Do not return deleted entries.
- [x] Browsing an empty namespace does not create a filesystem, open a Resource copy, create a missing catalog, or write to the namespace registry. A catalog failure is not an empty result.
- [x] Real-backend tests verify that the Management view lists the correct filesystems for the selected pair and that an empty read has no persistent side effects. An inventory-only grant does not expose paths or file contents.

**Scope and limits:** No file browsing, Residency changes, or replica controls. The existing filesystem list is namespace-scoped and its catalog-opening path can write registration state; this inventory must use a read-only path. See the [spec](../spec.md).
