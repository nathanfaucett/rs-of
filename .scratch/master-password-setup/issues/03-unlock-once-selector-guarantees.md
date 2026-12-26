# 03 — Unlock once opens every vault

Status: needs-triage

Work status: Resolved

Spec: `../spec.md`

## User outcome

The User enters the master password once after a lock. The selector then lists every vault the profile can open, and opening or switching between them never asks for a password again.

## Scope

- Codify and test the unlock-once guarantee across worlds: unlock opens the profile identity; the selector lists local vaults, owned account vaults, and accepted shared vaults that are cached or restored.
- Switch vault and create vault from the unlocked session keep the single identity and never prompt (existing `selectLocalVault`/`createLocalVault` behavior; keep and cover with tests).
- Lock vault, inactivity expiry, reload, and sign-out lock everything and return to the single unlock prompt.
- Verify the extension worker keeps the same guarantee through `vault:unlock` and session resume.

## Non-goals

- Changing what the selector lists (existing attach and restore rules stay).
- New lock policy behavior.

## Acceptance checks

1. Unlock once: every listed vault opens without a second password entry.
2. Switching between local, owned account, and accepted shared vaults never prompts.
3. Lock paths return to the one unlock prompt; nothing stays decryptable after lock.
4. Extension: popup unlock resumes the worker session without a second prompt.

## Dependencies

- Issues 01 and 02.

## Evidence and qualification limits

- `apps/password-manager/src/lib/vault/session.ts` (`selectLocalVault`, `createLocalVault`, `requireLocalIdentity`).
- `apps/password-manager/src/lib/shared/state/vault.svelte.ts` (`canSwitchVaults`, `switchLocalVault`).
- `apps/password-manager/src/lib/extension/worker.ts` session resume.
