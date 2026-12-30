# 50. Import from browsers and 1Password

Status: ready-for-agent

Blocked by: [04](04-item-rows.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User moves from a browser or 1Password without manual entry.

## Acceptance checks

- [ ] Import accepts CSV from Chrome, Edge, Firefox, and Safari, and the 1Password export format.
- [ ] A preview shows counts and data that cannot transfer before any write.
- [ ] The whole file is validated first. Import writes one batch and does not change existing items.
- [ ] The app reminds the User to delete the source file.
- [ ] Tests use synthetic files that match released exporters.

## Scope and non-goals

Non-goals: attachments and direct access to another manager's store.

## Current evidence

Import supports Bitwarden formats only.
