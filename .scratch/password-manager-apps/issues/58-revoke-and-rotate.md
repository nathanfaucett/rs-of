# 58. Remove a member and rotate the key

Status: ready-for-agent

Blocked by: [56](56-share-direct.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

An owner removes a person, and that person cannot read later changes.

## Acceptance checks

- [ ] Removal starts a new key epoch, wraps the key for remaining members, and encrypts current rows again.
- [ ] An interrupted rotation resumes and never leaves an unreadable row.
- [ ] A removed member with all later ciphertext cannot decrypt it.
- [ ] Updated peers refuse later edits from the removed member.
- [ ] An offline remaining member gets the new epoch and keeps pending edits.
- [ ] Two owner devices that revoke while offline converge on one member list and epoch.
- [ ] The UI states that the person can keep earlier data and lists passwords to change.
- [ ] Storage and direct shares pass. Attachment file keys rotate when ticket 53 is complete.

## Scope and non-goals

Non-goals: remote erasure and immediate global revocation.

## Current evidence

Revocation blocks later Storage exchange but does not change the vault key.
