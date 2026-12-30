# 56. Share a vault directly on web

Status: ready-for-agent

Blocked by: [08](08-move-identity.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Two web or extension Users share one vault with no account.

## Acceptance checks

- [ ] The owner selects a vault and makes an invitation that expires and works one time.
- [ ] Both people compare a code before the owner wraps the vault key.
- [ ] The member gets that vault only. They cannot see other vaults, the owner's identity record, or personal devices.
- [ ] Member records are signed by the owner. A member cannot add another member.
- [ ] The UI states that a direct share gives read and write access.
- [ ] A vault with Storage and direct members has one history.
- [ ] Two people with two devices each converge after offline edits.

## Scope and non-goals

Defines membership records. Non-goals: groups and per-item sharing.

## Current evidence

Sharing needs a Storage Resource Grant.
