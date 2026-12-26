# 02 — One password for account vaults

Status: needs-triage

Work status: Implemented, pending real-server acceptance

Spec: `../spec.md`

## User outcome

A signed-in User never sees a second password prompt. Account vaults use the same master password as local vaults.

## Scope

- Remove the account identity password prompt. "Create account vault" uses the unlocked profile identity credential; the UI passes no password.
- When the app creates the account identity for a subject, verify the candidate password against the profile identity first (decrypt the profile envelope with the same password). The account record keeps its own salt; the password string is identical.
- Clean-profile restore: sign-in restores the account identity envelope; the unlock screen accepts the same master password for restored account vaults. The setup gate does not block a profile that restored an account identity.
- Conflict rule: a restored account identity that does not open with the profile master password produces an explicit conflict message. No merge, no second prompt. The message names the resolution: change the profile master password or use a clean profile.
- Change master password rewraps every identity envelope on the profile: the local record and each synced account record that exists locally.

## Non-goals

- Sharing and member flows (a member keeps their own master password).
- Storage account identity resource format or creation keys.

## Acceptance checks

1. Signed-in User creates an account vault without any password prompt.
2. Account identity creation with a password different from the profile master password is refused before the account record is written.
3. Clean profile: sign-in plus restore unlocks account vaults with the same master password, with no second prompt.
4. Conflict case shows the explicit message and keeps local vaults locked-safe.
5. Change master password updates the local and account envelopes; the new password unlocks both worlds; vault keys and history are unchanged.

## Dependencies

- Issue 01 (setup gate and unlocked identity).

## Evidence and qualification limits

- `apps/password-manager/src/lib/auth/application.svelte.ts` (`openAccountIdentity`, account restore).
- `apps/password-manager/src/lib/vault/session.ts` (`createAccountVault`, `AccountCredential`).
- `apps/password-manager/src/lib/user-identity.ts` (`openUserIdentity`, `changeUserIdentityPassword`).
- Sync acceptance tests cover account identity restore on a clean profile (`pnpm --filter @ofsdk/password-manager test:sync`).
