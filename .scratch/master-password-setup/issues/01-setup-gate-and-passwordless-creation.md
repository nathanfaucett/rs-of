# 01 — Setup gate and passwordless vault creation

Status: needs-triage

Work status: Resolved

Spec: `../spec.md`

## User outcome

A first-time User sets the master password once before any vault exists. After setup, vault creation asks for a name only.

## Scope

- Add a setup status to the vault state machine: no identity on the profile means `setup` state, not `select-vault` with an empty list.
- Add the "Create master password" screen: password, confirm, strength rule, and the existing generator. On submit, create the local subject identity (`openUserIdentity` with the local subject) and leave it unlocked for the session.
- Gate all selector actions on setup: no create, unlock, sign-in-driven vault actions, or account restore actions before setup. Signing in before setup is allowed; vault actions still wait for setup.
- Remove the password and confirm fields from the vault-create forms in the web app and the extension. `createVault` stops taking a password; it uses the already-unlocked identity (`requireLocalIdentity`).
- Keep the lock screen prompt unchanged: one master-password field.
- Keep `confirmMasterPassword` for export unchanged.

## Non-goals

- Account identity behavior (issue 02).
- Selector listing guarantees (issue 03).

## Acceptance checks

1. Fresh profile shows the setup screen; no vault actions are reachable before setup.
2. After setup, the create form has no password fields and creates a vault immediately.
3. Wrong master password on the lock screen still fails; lock and unlock behavior is unchanged.
4. Extension popup: same setup gate and passwordless creation.

## Dependencies

- None.

## Evidence and qualification limits

- `apps/password-manager/src/lib/vault/session.ts` (`createVault`, `requireLocalIdentity`).
- `apps/password-manager/src/lib/shared/state/vault.svelte.ts` state machine.
- `apps/password-manager/src/routes/+page.svelte` create and unlock forms.
- `apps/password-manager/src/lib/extension/worker.ts` `vault:create` message.
