# 05: Compose Device history and retire cross-context persistence access

**What to build:** Installation security synchronizes Device records through a Device-owned adapter and composes the complete Device security context through IdP, Management, and Device capabilities. The legacy raw-database security protocol is deleted.

**Blocked by:** 03 — Compose IdP history through an owner adapter; 04 — Move Management policy history behind its owner adapter.

**Status:** ready-for-agent

**Work status:** open

**Scope:** Add the Device public-history adapter and approval port, compose combined Management and Device histories, remove remaining cross-context database handles and the superseded protocol, and update process composition and tests.

**Non-goals:** Do not change Device approval, revocation, Resource Selection, Resource Grants, or the security synchronization wire protocol. Do not claim complete offline convergence or immediate global revocation.

**Current evidence or qualification limits:** Device currently constructs its repository from another context's database and coordinates all three owners. Existing candidate, history, and owner-boundary tests cover focused behavior; complete revocation and multi-Device convergence remain outside this ticket's qualification.

- [ ] Device owns its public Device projection and history validation behind its adapter.
- [ ] Installation security composes combined Management and Device histories without raw cross-context database handles.
- [ ] Endpoint approval and learned revocation are checked through a narrow Device port at the existing admission points.
- [ ] The legacy cross-context security protocol and obsolete dependencies are deleted with no compatibility implementation.
- [ ] Public history and denial behavior remain compatible at the current wire seam.
- [ ] Focused security suites and local composition or owner-process tests pass.
