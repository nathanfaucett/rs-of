# 06: Caller-scoped inventory includes shared Resources

Status: ready-for-agent

**What to build:** the caller-scoped inventory and list routes return the caller's own Resources plus the Resources where the caller is a member. Each shared entry carries the owner subject and the member role, so a Device administrator can find a shared Resource for placement. Route parameters keep their current shape: an existing query keeps working and simply returns more rows for the caller's own subject. Selection is unchanged: a shared Resource is selected under the owner subject, and native replication stays gated on Selection and Device approval, not on grants. The OpenAPI document regenerates and the generated clients rebuild with the new entry fields.

**Blocked by:** 03 (Access resolver and SQL member access)

- [ ] A caller's inventory and list responses include own Resources plus Resources where the caller is a member.
- [ ] Each shared entry carries the owner subject and the member role; own entries are unchanged in shape.
- [ ] A revoked member's shared entry disappears from later listings.
- [ ] The Management inventory path still works with its current parameters and returns the same rows plus shared memberships for the queried subject.
- [ ] Selection behavior and its tuple are unchanged, with a recorded rationale that native replication stays Selection-gated.
- [ ] The OpenAPI document regenerates, and the generated clients build, type-check, and lint.
- [ ] Router tests cover own-plus-shared listing, entry fields, and disappearance after revocation.
