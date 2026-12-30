# 55. Use attachments in native apps

Status: ready-for-agent

Blocked by: [25](25-android-sync.md), [32](32-ios-sync.md), [54](54-attachments-direct.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A desktop, Android, or iOS User adds and opens attachments offline.

## Acceptance checks

- [ ] Files work through both sync paths on each system.
- [ ] The User adds from system pickers. Mobile can add a photo.
- [ ] The app opens content from memory where possible. Any temporary plaintext file is removed on lock and next start.
- [ ] Mobile does not download large files on a metered network without permission.
- [ ] Low storage gives a clear error and keeps the item.

## Scope and non-goals

The iOS AutoFill snapshot excludes attachments.

## Current evidence

No native Password Manager app exists.
