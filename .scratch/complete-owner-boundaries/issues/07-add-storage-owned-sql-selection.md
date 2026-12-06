# 07: Add Storage-owned SQL Selection and native replication

**What to build:** An authorized Resource owner can create, read, and remove SQL Selection through Storage and the management application. Selection names one approved Device and one exact User/Application SQL Resource. Storage validates Management Permission, Device approval and configuration, and Resource access independently. One approved Device can hold authorized SQL Replicas for multiple Users. Native SQL replication uses only the Storage runtime, while Password Manager browser synchronization remains independent of Selection.

**Blocked by:** 05 — Hide persistence engines behind public Database facades; 06 — Establish Installation-level Device lifecycle.

**Status:** ready-for-agent

- [ ] Storage persists and serves current desired SQL Selection for an exact `(User subject, Application, Resource, Device)` relationship.
- [ ] Generated Storage clients and the management application support Selection create, read, and delete without Device Selection APIs.
- [ ] Selection administration requires current Management Permission, approved Device configuration, and exact Resource access.
- [ ] Desired Selection is distinguishable from Replica readiness and is not presented as synchronization completion.
- [ ] Two Users can select their SQL Resources onto the same approved Device and retain namespace-isolated Replicas.
- [ ] Native SQL exchange resolves trusted current policy on both peers and never trusts handshake namespace or Selection claims.
- [ ] SQL deselection retires only the exact Device-local Replica and leaves the Resource and other Replicas intact.
- [ ] Password Manager browser synchronization passes without SQL Selection.
- [ ] Public multi-User SQL Selection and replication acceptance passes; offline convergence and complete revocation qualification remain assigned to ticket 10.
