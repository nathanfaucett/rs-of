# Master Password Setup Gate and One-Password Unlock

Status: needs-triage

## Problem Statement

The Password Manager does not have an explicit master-password setup step. The first vault-create form asks for a "master password" and creates the User identity as a side effect (`apps/password-manager/src/lib/vault/session.ts`, `createVault`). A signed-in User then gets a second password world: "Create account vault" prompts for a separate account identity password (`apps/password-manager/src/lib/auth/application.svelte.ts`, `openAccountIdentity`).

The result is unclear and wrong for the product intent:

- The User cannot tell that the first password is the master password for every later vault.
- A signed-in User may hold two passwords: one for local vaults and one for account vaults.
- Vault creation that changes identity state (creating an identity) looks like a per-vault action.

## User Outcome

1. On first use, the User sets up a master password once, before any vault exists.
2. After setup, creating a vault asks only for a vault name. No password prompt appears on vault creation, local or account.
3. One master password unlocks everything. The User enters it once after a lock and can open every vault in the selector without further passwords.
4. The master password works across devices: a clean browser profile signs in, restores the account identity, and unlocks with the same master password.

## Current Evidence

- Identity record: one per subject in its own database, RSA-2048-OAEP key pair, private key wrapped with PBKDF2-SHA-512 plus AES-256-GCM (`apps/password-manager/src/lib/user-identity.ts`).
- Vault keys: one random 256-bit key per vault, stored in protected key rows encrypted to an identity public key. The password never encrypts item data (`apps/password-manager/src/lib/vault/encrypted-vault.ts`).
- Unlock-once within an identity already exists: `createLocalVault` and `selectLocalVault` reuse the unlocked identity without a prompt (`apps/password-manager/src/lib/vault/session.ts`).
- The account identity prompt is a second password world (`apps/password-manager/src/lib/auth/application.svelte.ts`).
- The web create form has master-password and confirm fields (`apps/password-manager/src/routes/+page.svelte`).

## Solution

### Target model

- One master password per browser profile. It protects the local identity and the retained account identities. Each identity keeps its own envelope and salt.
- The password wraps only the identity private key. Vault keys stay random and are protected to identity public keys. The vault format does not change.
- Setup gate: when the profile has no identity, the app shows a "Create master password" screen with password, confirm, and the generator. Vault actions are unavailable until setup completes. Setup creates the identity under the local subject and leaves it unlocked.
- Vault creation never prompts for a password. Local, account, and extension creation use the unlocked profile. The create form asks for a name only.
- One unlock prompt: the lock screen asks for the master password once. Unlocking opens the identity; the selector then lists every vault the profile can open and switching needs no re-entry.
- Account identity uses the same password. When the app first creates the account identity for a subject, it verifies the candidate password against the profile identity before writing the account record. The account record uses its own salt; the password string is the same.
- Conflict rule: if a restored account identity does not open with the profile master password, the app shows an explicit conflict message and does not merge or prompt twice. The User resolves it by changing the profile master password to match the account or by using a clean profile. This case exists only when a profile meets an account set up elsewhere with a different password.
- Change master password rewraps the identity envelope or envelopes that exist on the profile (local record and synced account record). Vault keys and item history stay untouched.
- Export keeps the existing master-password confirmation.
- The server never receives the master password.

### Non-goals

- Per-vault passwords.
- Password hints, recovery codes, or server-side master-password storage.
- Migration of retired vault formats.
- Changes to sharing: a member still unlocks with their own master password and their own identity.

### Compatibility

Persisted data keeps its format: identity envelopes, protected vault-key rows, and vault databases stay as they are. This is a flow and contract change, not a data-format change. No migration is required. The account identity creation key and Storage behavior stay unchanged. The retired extension session capability is discarded on upgrade. The extension can unlock existing vaults with their master password.

## Acceptance Checks

1. Fresh profile: the app shows the setup screen before any vault list or create action is possible.
2. After setup: the create form asks only for a name; local, account, and extension vault creation never prompt for a password.
3. Lock, then unlock once: every vault in the selector opens without further prompts.
4. Account identity creation on a profile with setup: succeeds only with the same master password; a different password is refused before the account record is written.
5. Conflict case: a restored account identity that does not match the profile password produces the explicit conflict message; no silent second password world.
6. Change master password: the new password unlocks the vaults; the old password is rejected; vault keys and item history are unchanged.
7. Clean profile: sign-in restores the account identity and owned vault history and unlocks with the same master password (north-star workflow step 5).
8. The extension popup has the same setup gate and passwordless creation.

## Dependencies

- Existing identity, vault key, and Storage sync behavior.
- The SDK account restore path for clean-profile recovery.

## Milestone

Advances the north-star workflow in `docs/goal.md` (steps 1-5) and milestone M2/M3 user paths.
