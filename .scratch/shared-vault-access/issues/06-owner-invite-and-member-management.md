# 06: Owner invite flow and member management

Status: ready-for-agent
Work status: resolved

**What to build:** an owner manages the members of a vault from the application. The owner invites a User by subject with a read-only or read-write role, which creates a grant in the pending state with no key material. The owner's application shows the member list with role and state. When a member submits its public key, the owner's application wraps the vault key to that public key — while the vault is unlocked, and again on later wakeups — and stores the protected key in the grant, which becomes ready. The owner can revoke a pending, keyed, ready, or claimed grant at any time. No key material ever leaves the owner's device in plaintext, and no secret is sent out of band.

**Blocked by:** 02 (Vault key and protected key rows), 05 (One sync attachment and one Room binding per database), and the shared Storage Resource plan's grant routes (ticket 02 there), which must carry the grant state machine (pending, keyed, ready, claimed) and the member public-key field.

- [x] The owner creates a grant for a named member subject and a role; the grant starts in the pending state with no key material.
- [x] The application shows the member list with role and state, and a keyed grant is visible to the owner.
- [x] While the vault is unlocked, and again on visibility, focus, or page-show wakeups, the owner's application wraps the vault key to the submitted public key with the context prefix and stores the protected key in the grant.
- [x] A revoked grant can no longer be wrapped, claimed, or used, and the owner sees the revoked state.
- [x] No plaintext key material leaves the device, and no out-of-band secret exists in the flow.
- [x] The browser test suite covers create, wrap on wakeup, revoke, and refusal to wrap a revoked grant through the public application surface.

## Notes

Delivered with this ticket: the owner side of the member flow in the password-manager application.
`$lib/auth/members.ts` carries the owner grant calls on the Storage client, and
`$lib/auth/application.svelte.ts` holds the member list, the wakeup listeners, and the public
surface (`inviteMember`, `revokeMember`, `refreshMembers`, `members`, `memberError`, `subject`).
The owner's subject comes from the signed-in session. The invite is refused for a blank subject,
for the owner's own subject, and for a subject that already holds a live grant, because a second
invite would reset that grant and discard the member's submitted public key. The member list keeps
the `revoked` state locally, because the server deletes a revoked grant and the owner must still
see that the member was removed. The Settings page shows the member list with a `Vault members`
card.

The wrap reads the vault key from the unlocked vault state: `VaultHandle` keeps the raw vault key
bytes only while the vault is unlocked, erases them on close, and `wrapVaultKey` produces the
protected key with the vault context prefix. `protected-vault-key.ts` gained `createVaultKey`,
`protectVaultKey`, `openVaultKey`, `readProtectedVaultKey`, and `wrapVaultKeyToMember`;
`createProtectedVaultKey` and `unwrapProtectedVaultKey` are gone, and their call sites use the new
functions. The member list is server state for one vault, so it survives the vault lock, while the
wrap only runs while the vault is unlocked.

`@ofsdk/sdk` needed the owner grant calls: `StorageAccess` gained
`findSqlDatabaseByCreationKey`, `putResourceGrant`, `listOwnedResourceGrants`,
`wrapResourceGrant`, and `revokeResourceGrant`, with the grant types re-exported. Ticket 07 adds
the member-side calls to the same seam. `packages/storage-client/types` was rebuilt because the
checked-in declarations were stale against the regenerated source.

Qualification limits: the mocked-SDK vitest browser suite is the only coverage here. The real-backend
two-actor share workflow is ticket 08's gate, so the wrap is not yet qualified against the real
server state machine. Browser coverage is Chromium only. The `@ofsdk/sdk` Playwright browser suite
fails 21 of 29 tests in this environment with `Invalid signaling URL` both before and after this
change; those tests need a local signaling server, and the suite's `vitest run` part passes. The
owner's member list lives in memory for the session; a page reload lists the members again only
after a refresh or a wakeup.

## Blocker resolved (2026-12-15)

The Storage Resource grant contract change is on the `shared-vault-access` integration branch.
The contract carries the four grant states (`pending`, `keyed`, `ready`, `claimed`) and a member
`publicKey` field, with separate member-key and wrapped-key routes: the owner creates a pending
grant, the member submits its public key, the owner wraps the vault key, and the member claims.
`openapi/storage.json`, `packages/storage-client`, and `services/storage-api-client` are
regenerated. Application code can start.
