# 08: Add Storage-owned KV Selection and Replica isolation

**What to build:** An authorized Resource owner can manage KV Selection through the same Storage-owned model used for SQL. One approved Device can retain KV Replicas for several Users and Applications without sharing namespaces or cleanup. Native KV history exchange uses the Storage replication runtime and current Device, Management, Resource, and Selection policy. SQL and Password Manager behavior remains unchanged.

**Blocked by:** 07 — Add Storage-owned SQL Selection and native replication.

**Status:** ready-for-agent

- [ ] KV Selection uses the exact `(User subject, Application, Resource kind, Resource ID, Device)` relationship through Storage and generated clients.
- [ ] Selection administration enforces Management Permission, Device approval and configuration, and exact KV Resource access.
- [ ] Multiple Users and Applications can hold isolated KV Replicas on one approved Device.
- [ ] Native KV history exchange validates current policy independently on both peers and uses the existing KV owner protocol.
- [ ] KV deselection retires only the selected Device-local KV Replica and does not delete the logical Resource or affect SQL or filesystem state.
- [ ] Cleanup and conflict handling for one namespace cannot enumerate, activate, or remove another namespace's copies.
- [ ] SQL Selection and replication checks still pass, and Password Manager requires no KV or Device Selection.
- [ ] Public multi-User and multi-Application KV Selection and Replica-isolation acceptance passes.
