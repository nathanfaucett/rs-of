# 04 — Docs and acceptance updates

Status: needs-triage

Work status: Implemented, pending real-server acceptance

Spec: `../spec.md`

## User outcome

Documentation states the implemented model: setup once, one master password, unlock once for every vault.

## Scope

- Update `apps/password-manager/README.md`: replace the vault-create password description with the setup gate; describe one master password for local and account vaults; remove the separate account-password wording; keep current behavior separate from any remaining limits.
- Update the Chrome extension section for the setup gate in the popup.
- Update the sync acceptance documentation where it mentions entering the account master password.
- Update `docs/goal.md` only if the north-star wording needs the setup step made explicit.
- Extend the browser acceptance checks (sync and offline suites) for: setup gate on a fresh profile, passwordless creation, unlock once across local and account vaults, and the conflict message.

## Non-goals

- Glossary changes (terms stay: master password, User identity, vault key).

## Acceptance checks

1. Stable docs describe only implemented behavior and do not link to `.scratch` or `.tmp`.
2. The acceptance suites run green with the new steps.

## Dependencies

- Issues 01-03.

## Evidence and qualification limits

- Current wording: `apps/password-manager/README.md` lines 9-14, 46, and the Chrome extension section.
