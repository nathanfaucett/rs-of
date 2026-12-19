# 04: Move Management policy history behind its owner adapter

**What to build:** Management owns the public projection and history exchange for roles, permissions, and assignments. Installation security synchronizes identity-policy history through the Management adapter introduced beside the IdP adapter.

**Blocked by:** 03 — Compose IdP history through an owner adapter.

**Status:** ready-for-agent

**Work status:** resolved

**Scope:** Move Management policy projection ownership out of IdP, add the Management adapter to the neutral composition module, migrate identity-policy history, and remove the old projection definitions and path.

**Non-goals:** Do not change role, permission, assignment, or administrative authorization semantics. Do not migrate Device records or Selection.

**Current evidence or qualification limits:** The current IdP public security projection includes Management policy tables, while Device coordinates their exchange. Existing permission-boundary and security-history tests cover current behavior.

- [ ] Management defines and validates every public policy table, column, value, schema, and history unit it owns.
- [ ] IdP no longer defines the Management role, permission, or assignment projection.
- [ ] Installation security completes identity-policy exchange through the Management adapter.
- [ ] Deleted or stale policy cannot be restored by an unauthorized or unreviewed peer history.
- [ ] The existing history wire format and authorization behavior remain unchanged.
- [ ] Focused Management and Installation security tests pass through public owner interfaces.
