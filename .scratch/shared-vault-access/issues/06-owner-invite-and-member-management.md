# 06: Owner invite flow and member management

Status: ready-for-agent

**What to build:** an owner manages the members of a vault from the application. The owner invites a User by subject with a read-only or read-write role, which creates a grant in the pending state with no key material. The owner's application shows the member list with role and state. When a member submits its public key, the owner's application wraps the vault key to that public key — while the vault is unlocked, and again on later wakeups — and stores the protected key in the grant, which becomes ready. The owner can revoke a pending, keyed, ready, or claimed grant at any time. No key material ever leaves the owner's device in plaintext, and no secret is sent out of band.

**Blocked by:** 02 (Vault key and protected key rows), 05 (One sync attachment and one Room binding per database), and the shared Storage Resource plan's grant routes (ticket 02 there), which must carry the grant state machine (pending, keyed, ready, claimed) and the member public-key field.

- [ ] The owner creates a grant for a named member subject and a role; the grant starts in the pending state with no key material.
- [ ] The application shows the member list with role and state, and a keyed grant is visible to the owner.
- [ ] While the vault is unlocked, and again on visibility, focus, or page-show wakeups, the owner's application wraps the vault key to the submitted public key with the context prefix and stores the protected key in the grant.
- [ ] A revoked grant can no longer be wrapped, claimed, or used, and the owner sees the revoked state.
- [ ] No plaintext key material leaves the device, and no out-of-band secret exists in the flow.
- [ ] The browser test suite covers create, wrap on wakeup, revoke, and refusal to wrap a revoked grant through the public application surface.

## Blocker (recorded 2026-12-15)

Blocked by the Storage Resource grant contract. `shared-storage-resources` tickets 01-09 are
closed, so grant routes, access resolution, member sync sessions, attach by Resource ID, and the
shared inventory exist. The grant contract still holds one opaque `wrappedKey` and a two-state
machine (`Pending`, `Claimed`). This spec's two-phase invite needs the four states (pending,
keyed, ready, claimed) and a member public-key field, so a member's public key can be bound to
its token subject before the owner wraps the vault key. No application code in this ticket range
can start before that contract change lands.
