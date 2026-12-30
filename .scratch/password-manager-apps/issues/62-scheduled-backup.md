# 62. Schedule desktop backups

Status: ready-for-agent

Blocked by: [11](11-desktop-item-work.md), [61](61-backup-restore.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A desktop User gets encrypted backups without action.

## Acceptance checks

- [ ] The User selects a folder, interval, and number of versions.
- [ ] The app verifies each file before it removes an old version.
- [ ] Backups run while the vault is locked, or the UI shows that one waits for unlock.
- [ ] A missing folder or full disk shows a warning and keeps old versions.
- [ ] The app shows the time of the last verified backup.

## Scope and non-goals

Non-goal: a cloud storage integration.

## Current evidence

No native Password Manager app exists.
