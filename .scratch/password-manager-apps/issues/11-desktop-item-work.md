# 11. Do daily item work on desktop

Status: ready-for-agent

Blocked by: [10](10-desktop-local-vault.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A desktop User does all current web item work offline.

## Acceptance checks

- [ ] Several vaults, all item types, folders, favorites, search, filters, history, trash, generation, import, and export work.
- [ ] Import and export use system file dialogs. No plaintext file remains except an export that the User requests.
- [ ] One shared UI flow test runs against web and desktop.
- [ ] The UI uses capability checks and no per-platform copies.

## Scope and non-goals

Uses the native store and transport from ticket 10. Non-goal: new item features.

## Current evidence

No native Password Manager app exists.
