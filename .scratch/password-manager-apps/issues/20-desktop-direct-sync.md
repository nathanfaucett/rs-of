# 20. Sync desktop directly

Status: ready-for-agent

Blocked by: [05](05-staging-macos-windows.md), [07](07-sync-all-vaults.md), [19](19-desktop-pairing.md), [SQL sync 05](../../sql-sync/issues/05-unified-delta-staging-migrations-and-publication.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User edits any vault offline on desktop, web, or extension, and the devices converge with no account.

## Acceptance checks

- [ ] The crate implements the signed connection and frame protocol with no wire change.
- [ ] Desktop converges with web, extension, and desktop, with several vaults.
- [ ] Sync works while vaults are locked and needs no vault key.
- [ ] A removed or unapproved device gets no data.
- [ ] An interrupted transfer resumes or retries without lost edits.
- [ ] The Linux app works when the webview has no WebRTC.

## Scope and non-goals

Uses the library from ticket 18. Non-goal: connection across networks.

## Current evidence

Browser clients sync through WebRTC data channels.
