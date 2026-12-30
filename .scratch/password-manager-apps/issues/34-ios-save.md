# 34. Save logins on iOS

Status: ready-for-agent

Blocked by: [33](33-ios-fill.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User saves a new login from the AutoFill interface and finds it in the app and on other devices.

## Acceptance checks

- [ ] The extension writes each new or changed login to an encrypted outbox in the App Group.
- [ ] The app merges each entry one time, also after a crash during the merge.
- [ ] The extension can fill a saved login before the app merges it.
- [ ] An update keeps the old password in history.
- [ ] A damaged or replaced outbox entry is refused and reported.

## Scope and non-goals

Use system save support where the iOS version has it. Otherwise provide creation in the extension.

## Current evidence

The extension and app run in separate processes.
