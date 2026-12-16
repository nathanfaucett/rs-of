# 07: Member joins a shared vault and unlocks with their own password

Status: ready-for-agent

**What to build:** a member accepts an invite and works on the shared vault with their own password. After sign-in, the application lists the grants addressed to the member. It ensures an identity exists, submits the member's public key into a pending grant, and waits. When the grant is ready, the application decrypts the protected key with the member's own identity private key, creates the local vault database, writes the protected key row, claims the grant, attaches the database to the shared Resource by its Resource ID, pulls the rows, and unlocks. The vault then appears in the member's selector and syncs in the background. A read-only member's write actions are denied by the server, and the application shows the denial instead of silently losing the edit. A member's password change re-wraps only their own identity key and disturbs nothing else.

**Blocked by:** 01 (User identity keypair), 02 (Vault key and protected key rows), 03 (One local database per vault), and the shared Storage Resource plan's grant routes (02 there), access resolution (03 there), member sync sessions (04 there), and attach by Resource ID (07 there).

- [x] The member sees the grants addressed to their subject after sign-in, with role and state.
- [x] The member's application submits its public key into a pending grant and creates an identity first when none exists.
- [x] On a ready grant, the member decrypts the protected key with its own password-derived identity, creates the local vault database, writes the protected key row, claims the grant, and unlocks.
- [x] The shared vault appears in the member's selector and syncs by Resource ID in the background.
- [x] The member unlocks with only their own password; the owner's password is never used.
- [x] A read-only member sees a clear denial on write actions, and no local edit is silently dropped.
- [x] The member's password change re-wraps only their identity key; the vault data, the owner's access, and the other members are unaffected.
- [x] A revoked member's later exchange is denied, and their local copy still unlocks offline, matching the documented no-erasure policy.
- [x] The browser test suite covers submit, claim, unlock, read-only denial, password change, and revocation through the public application surface.

## Notes

The join flow needs no join code and no out-of-band secret. The member proves their subject with their own sign-in token when they submit the public key.

## Blocker resolved (2026-12-15)

The Storage Resource grant contract change is on the `shared-vault-access` integration branch.
The contract carries the four grant states (`pending`, `keyed`, `ready`, `claimed`) and a member
`publicKey` field, with separate member-key and wrapped-key routes: the owner creates a pending
grant, the member submits its public key, the owner wraps the vault key, and the member claims.
`openapi/storage.json`, `packages/storage-client`, and `services/storage-api-client` are
regenerated. Application code can start.

## Delivered with this ticket:

The member side of the shared vault flow in the password-manager application.
`$lib/auth/invites.ts` carries the member grant calls on the Storage client, and
`$lib/auth/application.svelte.ts` holds the invite list, the wakeup listeners, and the public
surface (`invites`, `inviteError`, `acceptInvites`, `syncError`, `syncErrors`). The member's own
subject comes from the signed-in session, and `acceptInvites` opens or creates that User's identity
with the member's password, submits the public key into a pending grant, decrypts a ready grant's
wrapped vault key, writes the local vault database and its protected key row through
`joinSharedVault`, claims the grant, and unlocks. `openWrappedVaultKey` reads the vault context out
of the wrapped key itself, so a wrapped key another identity owns fails closed.
`$lib/vault/storage/local-shared-vaults.ts` records, per local database, the shared Resource ID and
the User identity that opens it, because a member has no creation key for the shared Resource and a
later sign-in must attach the same database to the same Resource. `LOCAL_IDENTITY_SUBJECT` moved to
that module, `VaultIdentity` carries the optional subject, and a backup restore carries the exported
identity record's subject. The application keeps the server's denial per database and the vault view
shows it, so a read-only member's refused write is never silently dropped. The selector gains a
`Shared vaults` card where the member accepts with their own password. The mocked-SDK suite covers
listing, submit with a generated identity, identity adoption, join with claim and attach by Resource
ID, read-only denial, password change, and revocation with an offline local copy; `vault.test.ts`
covers the durable binding, the member-side unlock, and a wrong password failing closed.

## Qualification limits:

Browser coverage is Chromium-only; the mocked-SDK suite proves the application's own behavior with
a fabricated Storage server, so the real-backend two-actor share workflow and the read-only and
revoked exchanges against a live server stay unqualified until a later acceptance spec runs.
