# Shared vault access: per-User identity keys and per-User protected vault keys

Status: ready-for-agent
Work status: resolved

Extends the north-star workflow in `docs/goal.md` with vault sharing between Users. It depends on the shared Storage Resource work tracked in `shared-storage-resources` (grant routes, access resolution, member sync sessions, attach by Resource ID). It does not change the M2 or M3 qualification claims in `README.md`.

## Problem Statement

The password-manager vault is single-User by construction. One password-derived key wraps one account key, and one account key encrypts every row. A second User cannot read or write the vault, and no server mechanism exists to give them access.

Sharing must keep the platform rule: the server stores ciphertext and never receives a vault password or key material. Each User must unlock the shared vault with their own password, so that the owner's password is never needed by a member, and a member's password change never disturbs the vault data or the other members.

## Solution

Follow the established multi-User vault-sharing pattern (Bitwarden's organization model, adapted to this platform):

1. **Key hierarchy.** A User's password derives a User wrapping key (PBKDF2-SHA-512, per-User salt). The User wrapping key protects a per-User RSA-OAEP-2048 identity keypair (the private key only; the public key is public). Each vault has one random vault key that encrypts all rows. Each User with access holds a protected vault key: the vault key RSA-encrypted to that User's public key. The unlock chain is: password → User wrapping key → identity private key → protected vault key → vault key.
2. **Protected keys travel with the vault.** Each protected vault key row is opaque and lives in the synced vault data, so a User's devices receive their own row through the ordinary sync path, on the server and over a direct Room. The row carries no User subject; the User's own password unwraps exactly the rows intended for them, so members do not enumerate each other.
3. **One User, one identity, every device.** The identity record (salt, public key, encrypted private key) lives in a User-level record synced to the User's own namespace. A second device adopts the same identity, so an invite addressed to that identity works on every device.
4. **Two-phase invite, no out-of-band secret.** The owner names the member subject and role. The member's application submits its public key into the grant. The owner's application then RSA-wraps the vault key to that public key. The member accepts and the claim completes. No join code transits, and no public-key directory endpoint is added.
5. **Password change re-wraps one key.** It re-encrypts the User's identity private key under the new wrapping key. Vault rows and every protected vault key are unchanged.
6. **Revocation keeps platform semantics.** Removing a grant blocks later server work. It does not erase the member's local copy, and it does not transfer Ownership.

Compatibility decision: the project is unreleased. The vault format, the backup format, and the local store layout change wholesale. Old local vault data and old backup files stop working; the reset is documented. No migration, no version field, no legacy path, and no dual implementation.

## User Stories

1. As a vault owner, I want to give another User read-write access to one vault, so that we work on the same data through the cloud provider.
2. As a vault owner, I want to give another User read-only access to one vault, so that they can follow my data without changing it.
3. As a vault owner, I want my own password to keep unlocking my vault exactly as today, so that nothing about owning a vault changes for me.
4. As a member, I want to unlock the shared vault with only my own password, so that I never need the owner's password.
5. As a member, I want my password change to leave the vault data and the other members untouched, so that a personal credential change is not a coordinated event.
6. As an owner, I want to see the members of a vault and remove one, so that I control who has access.
7. As an owner, I want the invite to need no secret that can leak in a chat, so that a stolen invite message grants nothing.
8. As an owner, I want the server to store only ciphertext, so that a server compromise does not expose vault keys.
9. As a member, I want the other members' key material to be unreadable to me, so that co-members cannot enumerate or impersonate each other.
10. As a User with two devices, I want my second device to unlock the same vaults with my password, so that a new device is not a second identity.
11. As a User restoring on a clean browser profile from an encrypted backup, I want to unlock with the password used to make the backup, so that recovery works without the server.
12. As a User restoring on a clean browser profile through the server, I want to sign in, pull my vaults, and unlock each with my password, so that recovery needs only my password.
13. As a member whose invite is pending, I want to accept it from any of my devices, so that I am not tied to one browser profile.
14. As an owner, I want a pending invite to stay valid until I revoke it, so that a member who signs in later can still accept.
15. As an owner, I want to revoke a pending invite and a settled member, so that access ends when I say so.
16. As a revoked member, I want my later synchronization to be denied, so that revocation is real at the server.
17. As a revoked member, I want my local copy to remain usable on my device, so that revocation matches the documented no-erasure policy rather than pretending otherwise.
18. As a locked-out owner, I want no flow that resets or bypasses my vault password, so that a lost password stays lost.
19. As a User with several vaults, I want a selector that lists all of my vaults and the vaults shared with me, so that I can open the right one.
20. As a member, I want the vault I joined to sync in the background after I unlock it once, so that my edits converge with the owner's.
21. As a User, I want my own vaults and my shared vaults to keep separate storage scopes, so that a shared vault never mixes into my private one.
22. As a User of direct device sync, I want a Room to bind one vault database, so that a Room never spans vaults with different members.
23. As a maintainer, I want one unlock implementation for owned and shared vaults, so that there is no second key path to review.
24. As a maintainer, I want the asymmetric key use visible in tests, so that a wrong-key decrypt fails closed.
25. As a maintainer, I want the old asymmetric self-check and the old account-key envelope deleted with the format change, so that no legacy key code remains.

## Implementation Decisions

### Key hierarchy and identity

- User wrapping key: PBKDF2-SHA-512 at the current iteration count, with a per-User salt. The salt and the iteration count live in the User's identity record.
- User identity: one RSA-OAEP-2048 (SHA-256) keypair per User. The private key is AES-256-GCM encrypted under the User wrapping key, with additional data binding the identity context (subject, salt, algorithm, iteration count). The public key is stored in the clear with the identity record.
- Identity record location: a User-level record in the User's own synced namespace, so every device of that User adopts the same keypair. Its creation key is stable and per-application. The record holds the salt, the public key, the encrypted private key, and the creation time.
- Vault key: one random 256-bit key per vault, AES-256-GCM with a fresh nonce per record. It replaces today's account key in every row ciphertext.
- Protected vault key: the vault key RSA-encrypted to one User's public key, with the vault context (vault identity, creation time) prefixed to the plaintext so a wrapped key cannot be moved between vaults.
- Unlock chain for every vault, owned or shared: password → User wrapping key → identity private key → protected vault key → vault key. There is no second unlock path.

### Storage layout

- One local SQL database per vault. The database name is stable on the device and doubles as the Storage creation key for an owned vault. The database that today holds the vaults keeps its name and creation key; every other vault database uses a vault-derived name that is also its creation key.
- A discovered vault (own or shared) opens in its own local database on the restoring device. Local names are a local choice; the same vault can carry different local names on different devices, and the vault selector lists a vault once, by its synced identity.
- The synced vault database holds the public vault metadata, the encrypted rows, and the protected vault key rows. The protected rows are opaque, carry no subject, and use a random row identity with the vault identity as the stable field. A User's password unwraps exactly the rows intended for them; a wrong identity fails closed.
- Load history: keep the row-level history policy shape for the encrypted tables; add the protected-key table to the synced records with opaque envelope fields. Load validation checks envelope shape (algorithm, iteration count, salt and ciphertext lengths, base64 form) without any decryption.
- The User identity record does not live inside any vault database. A device that discovers an existing synced identity adopts it and re-wraps its own protected vault key rows to the adopted identity, instead of creating a second identity.

### Invite and claim flow

- Grant states: pending (owner granted, no key material), keyed (member submitted its public key), ready (owner wrapped the vault key), claimed (member accepted). Revocation and deletion stay available from every state.
- Owner creates a grant for a named member subject and a role. No key material is present.
- The member's application lists its grants after sign-in, generates an identity if none exists, and submits its public key into the grant. The server binds the public key to the token subject at that moment.
- The owner's application, while the vault is unlocked and on later wakeups, sees a keyed grant, RSA-wraps the vault key to the member's public key, and stores the protected key in the grant. The owner first publishes the protected row in the vault Resource so a read-only member can restore it.
- The member's application sees a ready grant, decrypts the protected key with its identity private key, records the Resource binding, claims the grant, and attaches a pristine database by Resource ID. The database restores the vault metadata and protected-key row from the owner’s history before unlock.
- A pending or keyed grant stays valid until the owner revokes it or the member accepts, so a member who signs in later can still complete the flow.
- The rejected alternative: a one-time join code wrapped under a random secret, sent out of band. It needs no public key exchange, but it puts a bearer secret in a chat and gives the owner no proof of who accepted. Recorded as rejected.
- The rejected alternative: a public-key directory endpoint that any caller can read. It adds an identity surface that exposes member subjects and public keys to all Users. Recorded as rejected.

### Change and removal semantics

- Password change re-encrypts only the User identity private key under the new wrapping key. Protected vault keys and rows are unchanged, so a member's password change is invisible to the owner.
- There is no account recovery, no admin reset, and no emergency-access flow in this spec. A lost password loses the vault, exactly as today.
- Owner deletes a vault: the Resource is tombstoned (server work). A member's later synchronization is denied when it learns the tombstone; the member's local copy remains.
- Grant removal: later server work is denied when learned. The member's local copy remains usable offline.
- Deleting a shared vault locally removes only the local database.

### Application composition

- Sync attachment: one attachment per local vault database, keyed by database name in the sync status. A shared vault attaches by Resource ID; an owned vault keeps the creation-key path. Sign-out detaches every attachment and keeps every local database.
- Direct Room binding moves from profile level to database level: a Room binds one vault database, and a signed-in profile can bind a Room to one shared vault database without stopping the server exchange for the others. A Room created while signed out for an owned vault can bootstrap the password-encrypted local identity on a mutually approved Device with no local identity. It does not transfer signed-in User identities or replace a retained identity. The vault and identity databases stay separate.
- Encrypted backup: carries the exporting User's identity record and the protected vault key row together with the encrypted rows and the public vault metadata. Import unwraps with the password used to make the backup, on a clean profile, without the server. A restore into a profile that already has an identity adopts the backup identity only when the profile has no vaults yet.
- The per-vault asymmetric keypair, the account-key envelope, the authentication proof, and their validation are deleted. The asymmetric self-check is replaced by a failed-decrypt-closed rule for protected rows and identity records.
- Remove all format version constants and the tests that reject old formats.

### Boundaries

- No engine, protocol, or server-layout changes beyond the shared Resource work. The sync wire protocol does not change.
- No KV, filesystem, or other-kind vault sharing in this spec.
- No Management app UI change beyond what the inventory contract already prepares.
- No native replication gating change: a Room or a native replica stays gated by the existing approval and Selection rules.
- No account recovery, no emergency access, and no admin key reset.
- No user directory and no public-key directory endpoint.

## Testing Decisions

Good tests exercise external behavior through existing public seams: the vault handle, the vault state module, the encrypted backup format, and the application's own test suites. No new test seam is introduced, and the ideal number of seams is one: the application's public vault surface.

- **Local cryptography and data model:** the existing password-manager vitest browser suites are the prior art (the account-key, vault, backup, and startup suites, rewritten for the new key hierarchy). Tests assert: a vault unlocks with the owner's password; a member unlocks with only their own password; a wrong password fails closed; a protected row from another User fails closed; a password change re-wraps only the identity; a context prefix rejects a row copied from another vault; trial selection picks the User's row; identity adoption on a second device re-wraps the User's own protected rows.
- **Backup format:** the existing backup suite asserts that an export from an unlocked vault imports on a clean profile with the same password, that import does not overwrite an existing vault, and that a tampered protected row is refused without changes.
- **Application wiring:** the existing mocked-SDK suite (the authentication suite with a fabricated SDK) covers one attachment per database, per-database sync status, detach-all on sign-out, and per-database Room binding.
- **End-to-end share workflow:** the existing real-backend Chromium acceptance spec is the completion gate. It gains a two-actor scenario: the owner invites a member, the member submits its public key, the owner's unlocked application wraps the key, the member accepts and unlocks with its own password, both Users' edits converge, a read-only member is denied writes, and a revoked member's later exchange is denied. Unit and router tests alone do not qualify this workflow, per project validation policy.
- **Regression:** the existing offline, devices, and extension acceptance specs keep passing unchanged in behavior, because local vault use and direct Room sync do not change for a single User.

Qualification limits to record: browser coverage is Chromium-only; the share workflow is qualified only for the local composition; revocation does not promise remote erasure or immediate global blocking; a lost password is not recoverable by any flow in this spec.

## Out of Scope

- All server work: grant routes, the grant state machine, access resolution, member sync sessions, attach by Resource ID, inventory of shared Resources. That is the `shared-storage-resources` plan. Its grant ticket needs the state machine and the public-key field from this spec before this plan's end-to-end tests can run.
- A user directory, a public-key directory endpoint, or any new identity surface.
- KV, filesystem, or other-kind vault sharing.
- Management app UI, Selection changes, and native replication gating changes.
- Account recovery, emergency access, admin key reset, and any flow that unlocks a vault without the User's password.
- Migrations, version fields, compatibility shims, or legacy aliases.

## Further Notes

- External reference: the Bitwarden Security Whitepaper describes the pattern this spec adopts. Every User has an RSA keypair created at account creation; the private key is encrypted with the User's password-protected symmetric key; a member's protected organization key is the organization symmetric key RSA-encrypted to the member's public key by an existing member; the master-password chain is master password, password-based key derivation, the User symmetric key, the RSA private key, the organization key. This spec replaces Bitwarden's server-stored public key and per-item keys with our synced protected-key rows and a single vault key, because our Storage has no per-user public surface and the vault is one encrypted SQL store.
- The remaining asymmetric reuse in this spec is limited to identity keys. The old per-vault keypair and its public-key self-check are deleted.
- The invite handshake needs the owner's application to wake when a grant becomes keyed. Reuse the existing application wakeup events (visibility, focus, page show) plus a check while a vault is unlocked, rather than adding a push channel.
- Glossary additions needed: User identity keypair, protected vault key, and invite state. Definitions belong in the password-manager vocabulary and the shared glossary, with the ownership note that the application owns key material and Storage owns the opaque grant records.
- The app README's vault-format and synchronization sections, the reset script, and the bootstrap documentation need updates in the same change, because the local store layout, the backup format, and the Room binding all change.

## Comments
</content>
</invoke>
