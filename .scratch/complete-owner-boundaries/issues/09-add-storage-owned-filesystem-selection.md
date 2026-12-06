# 09: Add Storage-owned filesystem Selection and Residency boundaries

**What to build:** An authorized Resource owner can manage filesystem Selection through Storage and generated clients. One approved Device can hold namespace-isolated filesystem Replicas for multiple Users and Applications. Storage maps Selection to local Replica lifecycle while `offs` retains ownership of paths, metadata, content, Residency mechanics, and reconciliation. Users can distinguish Selection, Resource access, Residency, and content readiness in the management application.

**Blocked by:** 07 — Add Storage-owned SQL Selection and native replication.

**Status:** ready-for-agent

- [ ] Filesystem Selection uses the exact namespace, Resource, and Device relationship through Storage and generated clients.
- [ ] Selection administration enforces Management Permission, Device approval and configuration, and exact filesystem Resource access.
- [ ] Multiple Users and Applications can hold isolated filesystem Replicas on one approved Device.
- [ ] Filesystem metadata exchange uses current trusted policy and the existing `offs` owner protocol without handshake-derived authorization.
- [ ] Filesystem deselection retires only the selected local Replica and does not delete the logical Resource or affect SQL or KV state.
- [ ] Full and Passthrough Residency remain Device-local content policy and are not presented as Selection, ownership, or proof of content availability.
- [ ] Passthrough writes and unauthorized or unavailable content reads fail without changing Resource ownership or Selection.
- [ ] Public filesystem Selection, namespace-isolation, deselection, and Residency-boundary acceptance passes.
