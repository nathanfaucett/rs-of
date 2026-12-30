# 08. Move the identity to a new device

Status: ready-for-agent

Blocked by: [07](07-sync-all-vaults.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User approves a new device and opens every vault there with the same master password.

## Acceptance checks

- [ ] Pairing a personal device transfers the encrypted identity. The other side must confirm the same device code first.
- [ ] Pairing never replaces a different identity without an explicit choice.
- [ ] A device with local vaults can join. Its vaults move to the User's identity with no lost items.
- [ ] An account link uses the same identity. The different-account-password state is removed.
- [ ] A three-device test covers web and extension, with and without an account.

## Scope and non-goals

Owns identity transfer for personal devices. Sharing with a person is ticket 56.

## Current evidence

Identity transfer occurs only for a Room created while signed out. An account can have a different master password.
