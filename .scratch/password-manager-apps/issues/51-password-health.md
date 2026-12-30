# 51. Report weak and reused passwords

Status: ready-for-agent

Blocked by: [04](04-item-rows.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User finds the passwords to change first, offline.

## Acceptance checks

- [ ] The report lists weak, reused, and old passwords and HTTP sites.
- [ ] It opens the item and its website. A corrected item leaves the report at once.
- [ ] Results are not stored or synced.
- [ ] 5,000 items do not block the UI.
- [ ] Archived and trashed items are excluded.

## Scope and non-goals

Use an existing strength library. Shared UI, so native apps receive it.

## Current evidence

No report exists.
