# 07. Sync all vaults with one pairing

Status: ready-for-agent

Blocked by: [04](04-item-rows.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A web or extension User pairs two devices once, and all personal vaults sync directly.

## Acceptance checks

- [ ] One Room carries many vaults. The one-vault binding is deleted.
- [ ] A vault that is created or renamed on one device changes on the other. Deletion needs confirmation on the device that starts it.
- [ ] The User can exclude a vault on a device.
- [ ] Each connection authorizes each vault. An unapproved peer gets no data and no vault list.
- [ ] A vault can use direct sync, Storage sync, or both, with one history.
- [ ] Sync works while vaults are locked.
- [ ] The devices suite passes for web and extension with several vaults, offline edits, and restart.

## Scope and non-goals

Defines the pairing model that native clients implement in tickets 19 and 20. Non-goal: identity transfer changes.

## Current evidence

A profile stores one database name for its Room.
