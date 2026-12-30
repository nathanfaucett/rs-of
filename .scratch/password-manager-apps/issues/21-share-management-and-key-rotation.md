# 21. Manage shares on every client and rotate keys on revoke

Status: ready-for-agent

Blocked by: [20](20-account-free-sharing.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let an owner see who has access, remove a person, and know that later changes stay private.

## Acceptance checks

- [ ] Web, extension, desktop, and mobile can accept a share and list members. Web, desktop, and mobile can also invite, change a Storage role, and revoke.
- [ ] Revoke starts a new key epoch, wraps the new key for the remaining members, and encrypts current rows with it. An interrupted rotation resumes and never leaves an unreadable row.
- [ ] A revoked member cannot decrypt data written after the rotation, even with a full copy of the later ciphertext.
- [ ] An offline remaining member receives the new epoch and keeps their pending edits.
- [ ] Edits from a revoked member after the owner's revocation are refused by updated peers.
- [ ] The UI states that the removed person can keep data they already had. It lists the items to change.
- [ ] A member can leave a vault. An owner can transfer ownership after the new owner accepts.
- [ ] Two owner devices that revoke at the same time while offline converge on one valid member list and one current epoch.
- [ ] Tests cover Storage shares and direct shares.

## Scope and non-goals

Owns rotation and membership UI. `vault-core` supplies key epochs. Non-goals: remote erasure and immediate global revocation.

## Current evidence

Current revocation blocks later Storage exchange. It does not change the vault key.
