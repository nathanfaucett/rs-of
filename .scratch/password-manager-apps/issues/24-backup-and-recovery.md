# 24. Back up and recover without a server

Status: ready-for-agent

Blocked by: [02](02-vault-core-and-final-format.md), [05](05-desktop-app-and-native-store.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User who loses every device, or forgets the master password, recover their vaults if they prepared.

## Acceptance checks

- [ ] Setup offers a recovery key that the User can print or save. It wraps the identity key and is never stored in the vault in plaintext.
- [ ] A User with the recovery key and any synced copy or backup can set a new master password.
- [ ] Desktop can write an encrypted backup of all vaults to a selected folder on a schedule. It keeps a set number of versions and verifies each file after the write.
- [ ] Mobile and web can export the same backup file by User action.
- [ ] Restore on a clean device recovers all vaults, folders, trash, history, passkeys, and settings.
- [ ] A restored device joins existing devices without restoring deleted items or duplicating items.
- [ ] A damaged or truncated backup is refused before any write.
- [ ] The app reminds a User who has one device and no backup, Storage sync, or recovery key.
- [ ] The UI states that no one can recover the data without the master password or recovery key.

## Scope and non-goals

Owns the recovery key and the backup format. A backup uses `vault-core`. Non-goals: hosted recovery and recovery by a third party.

## Current evidence

The current recovery path is a manual password-protected Bitwarden JSON export of one vault. It omits trash and vault settings.
