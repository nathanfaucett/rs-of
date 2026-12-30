# 20. Share a vault without a server

Status: ready-for-agent

Blocked by: [09](09-all-vaults-one-password.md), [10](10-direct-sync-across-networks.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User share a vault with another person directly, for example within a family, with no account.

## Acceptance checks

- [ ] The owner selects a vault and creates an invitation. The invitee accepts with their own identity and master password.
- [ ] Both people compare a code before the owner wraps the vault key for the member's public key.
- [ ] The member gets the named vault only. They cannot see the owner's identity, other vaults, or personal devices.
- [ ] The owner's devices and the member's devices sync the shared vault with each other. Each connection authorizes each vault separately.
- [ ] Member records are signed by the owner. A member cannot add another member, and a changed record is refused.
- [ ] The UI states that a direct share gives read and write access.
- [ ] A shared vault can use direct sync, Storage sync, or both, with one vault history.
- [ ] An invitation expires and works one time.
- [ ] A test uses two people with two devices each, with offline edits on all sides.

## Scope and non-goals

Owns membership records, vault-scoped peer authorization, and the invitation UI on web, desktop, and mobile. Non-goals: groups and per-item sharing.

## Current evidence

Current sharing needs a Storage Resource Grant and the web app. A Room now accepts one approval list for one bound vault.
