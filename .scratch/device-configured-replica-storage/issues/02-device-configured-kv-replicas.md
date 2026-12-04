# 02: Store KV Replicas beside SQL without sharing a file

Status: ready-for-agent

**What to build:** An authorized Device can open and synchronize a KV Replica through `ofdb-kv` at its configured root in either deployment. SQL and KV use distinct files, including when they already share a database Resource ID.

**Blocked by:** 01: Store SQL Replicas at the Device-configured root.

- [x] KV uses the same validated Device root and User/Application namespace layout as SQL, with a distinct KV file. Do not mint a second Resource ID for a database that already has both capabilities.
- [ ] Two authorized Devices with different roots synchronize KV history, restart, and reopen the retained data through the owner contract. Verify the SQL and KV files stay distinct and neither stores content in the shared Node database.
- [ ] Catalog reads do not create KV data. Denied requests, unavailable roots, and missing retained copies do not create an empty copy or write elsewhere. Preserve Selection, deletion, and stale-handle fencing through cleanup and reselection.
- [x] Delete old shared-host and standalone KV placement, including generation-based KV paths. Leave existing stores untouched. No migration, version selector, fallback, metadata-only KV mode, or wire change.

Advances M3: Two-Device offline use and administration. Reuse the existing native SQL/KV integration workflow.

## Comments

Work status: in progress. Storage owner tests and the focused shared-control two-Device SQL/KV test passed. Deployment and volume qualification remain open.
