# 03: Show KV in the Storage inventory

Status: ready-for-agent
Work status: resolved

**What to build:** An authorized Management administrator can tell which databases in the selected User/Application namespace support KV and can see independently registered KV stores as distinct Resources.

**Blocked by:** [01: View SQL database inventory](01-sql-inventory.md)

- [x] List a database with confirmed SQL and KV capabilities once when they share a Resource ID. Use authoritative catalog evidence, not replica files or an open database handle.
- [x] Persist Storage-owned KV capability evidence on the shared database Resource ID. The current Storage model has no independent KV Resource identity; preserve existing IDs and content without adding general-purpose KV data operations.
- [x] The same view distinguishes confirmed absence from unavailable KV discovery. Do not label a Resource as KV when an older catalog entry cannot establish its capability.
- [x] Real-backend tests verify shared identity, independently cataloged KV where applicable, unavailable discovery, and isolation by User and Application. The inventory never returns KV keys or values or opens KV copies.

**Scope and limits:** The current public Storage contract does not list standalone KV stores. Native KV replication uses the database Resource ID. This ticket delivers catalog visibility, not new replication support. See the [spec](../spec.md).
