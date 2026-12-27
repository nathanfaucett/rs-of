# 01: Native database readiness and reconnect

**What to build:** Show what the local Node can verify for selected SQL and KV Replicas. Use the existing Storage view and normal local data handles. See the [spec](../spec.md).

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

Work status: resolved

- [x] Distinguish Selection, locally usable data, and verified exchange completion. Show unknown for a remote Device whose readiness the Node cannot verify.
- [x] Extend two-Node process checks for SQL and KV. Edit while disconnected, restart, reconnect, and verify results including a concurrent edit or delete.
- [x] Verify the readiness shown by Management against the composed backend. If the public response changes, regenerate the OpenAPI clients.
