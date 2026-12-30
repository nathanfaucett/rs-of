# 61. Back up and restore all vaults

Status: ready-for-agent

Blocked by: [60](60-recovery-key.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User who lost every device restores all vaults from one encrypted file.

## Acceptance checks

- [ ] One action exports all vaults, folders, trash, history, passkeys, and settings.
- [ ] The master password or recovery key opens the backup on a clean device.
- [ ] The app validates the whole file before a write. A damaged or truncated file changes nothing.
- [ ] A restored device joins other devices without duplicate or returned deleted items.
- [ ] The app reminds a User with one device and no backup, sync, or recovery key.
- [ ] Backups can include attachments when ticket 53 is complete.

## Scope and non-goals

Shared UI and `vault-core` format. Non-goal: a schedule.

## Current evidence

The current path exports one vault and omits trash and settings.
