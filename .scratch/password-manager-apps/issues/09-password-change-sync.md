# 09. Change the master password on all devices

Status: ready-for-agent

Blocked by: [08](08-move-identity.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User changes the master password once, and all devices use the new one after sync.

## Acceptance checks

- [ ] The change rewraps the identity only. Vault keys and items do not change.
- [ ] An offline device accepts the old password until it syncs, and then only the new one.
- [ ] Two concurrent offline changes have one deterministic result. The UI tells the User which password is active.
- [ ] No interruption or order of sync leaves a device that cannot unlock.
- [ ] The behavior is the same through direct sync and Storage.

## Scope and non-goals

Owns propagation and conflict behavior. The UI explains that a copy of the old encrypted identity still opens with the old password.

## Current evidence

A change now rewraps identity records that the current profile retains.
