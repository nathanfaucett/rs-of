# 17. Sync desktop through Storage

Status: ready-for-agent

Blocked by: [05](05-staging-macos-windows.md), [16](16-desktop-sign-in.md), [SQL sync 05](../../sql-sync/issues/05-unified-delta-staging-migrations-and-publication.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A signed-in User edits the same vault on web and desktop, and both converge.

## Acceptance checks

- [ ] The client uses the existing Storage WebSocket contract. It is not an Installation Device.
- [ ] The app syncs on local commit, start, resume, and network return. Retry limits match the SDK.
- [ ] Account restore, vault link, and accepted shares work on desktop.
- [ ] Offline edits on web and desktop converge after reconnect.
- [ ] Denied access and capacity errors show in sync status and do not retry without limit.
- [ ] The native client is a reusable crate, not app code.

## Scope and non-goals

Owns the native Storage client. Non-goal: native Device replication.

## Current evidence

The Storage attachment exists only in the browser SDK.
