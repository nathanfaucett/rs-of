# 60. Recover with a recovery key

Status: ready-for-agent

Blocked by: [04](04-item-rows.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User who forgets the master password sets a new one with a printed recovery key.

## Acceptance checks

- [ ] Setup offers a recovery key to print or save. The User can create or replace it later.
- [ ] It protects a second wrap of the identity. The app never stores the key in plaintext.
- [ ] Replacement makes the old key fail on updated devices.
- [ ] Recovery works offline with a local copy and with a copy restored through sync.
- [ ] The UI states that no one can recover data without the master password or recovery key.

## Scope and non-goals

Non-goals: hosted recovery and recovery by another person.

## Current evidence

No recovery path exists for a lost master password.
