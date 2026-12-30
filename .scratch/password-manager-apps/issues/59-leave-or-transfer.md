# 59. Leave a vault or transfer ownership

Status: ready-for-agent

Blocked by: [58](58-revoke-and-rotate.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A member can leave, and an owner can give the vault to another member.

## Acceptance checks

- [ ] Leave removes the local copy after confirmation and tells other members.
- [ ] The next owner device rotates the key after a member leaves.
- [ ] Transfer needs acceptance by the new owner. Exactly one owner exists after convergence.
- [ ] A Storage-backed vault states what happens to its Resource owner. The app does not claim a transfer that Storage does not support.
- [ ] Offline and concurrent changes have a tested result.

## Scope and non-goals

Non-goal: recovery of a vault whose owner is lost.

## Current evidence

Storage keeps a shared Resource in its owner's namespace.
