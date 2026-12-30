# 30. Keep a local vault on iOS

Status: ready-for-agent

Blocked by: [11](11-desktop-item-work.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

An iPhone or iPad User installs a development build and does all item work offline.

## Acceptance checks

- [ ] A tracked iOS project builds from a clean checkout on macOS. Project generation does not remove necessary changes.
- [ ] Setup, unlock, item work, import, and export work. Data survives termination.
- [ ] The vault is in the private app container, uses file protection, and is excluded from device backup.
- [ ] The layout works with safe areas, Dynamic Type, VoiceOver, and iPad split view.
- [ ] CI runs the local flow in a simulator.

## Scope and non-goals

The initial minimum is iOS 17. Non-goals: sync, biometrics, and AutoFill.

## Current evidence

No iOS project or macOS CI runner exists.
