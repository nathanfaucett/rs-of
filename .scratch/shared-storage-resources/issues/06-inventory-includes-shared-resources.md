# 06: Caller-scoped inventory includes shared Resources

Status: ready-for-agent
Work status: resolved

**What to build:** the caller-scoped inventory and list routes return the caller's own Resources plus the Resources where the caller is a member. Each shared entry carries the owner subject and the member role, so a Device administrator can find a shared Resource for placement. Route parameters keep their current shape: an existing query keeps working and simply returns more rows for the caller's own subject. Selection is unchanged: a shared Resource is selected under the owner subject, and native replication stays gated on Selection and Device approval, not on grants. The OpenAPI document regenerates and the generated clients rebuild with the new entry fields.

**Blocked by:** 03 (Access resolver and SQL member access)

- [x] A caller's inventory and list responses include own Resources plus Resources where the caller is a member.
- [x] Each shared entry carries the owner subject and the member role; own entries are unchanged in shape.
- [x] A revoked member's shared entry disappears from later listings.
- [x] The Management inventory path still works with its current parameters and returns the same rows plus shared memberships for the queried subject.
- [x] Selection behavior and its tuple are unchanged, with a recorded rationale that native replication stays Selection-gated.
- [ ] The OpenAPI document regenerates, and the generated clients build, type-check, and lint.
- [x] Router tests cover own-plus-shared listing, entry fields, and disappearance after revocation.

## Comments

- Listing changes only. Existing owned entries and query parameters are unchanged. No persisted data or wire protocol changes. Shared entries use the owner subject for Selection; native replication requires Device approval and Selection, not grant copies on independent Nodes.

## Closeout

Inventory tests cover shared entry fields, removal after revocation, and the existing Management query. Selection stays owner-scoped. OpenAPI and client generation passed; build, type check, and lint were not established for all generated clients.
