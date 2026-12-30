# 14. Fill and save on iOS

Status: ready-for-agent

Blocked by: [13](13-ios-app.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User fill and save passwords in iOS apps and Safari from the system AutoFill interface.

## Acceptance checks

- [ ] A Credential Provider Extension uses `vault-core` through a small Swift bridge. It starts no webview.
- [ ] The app writes an encrypted snapshot to the App Group with atomic replacement. The extension never opens the app database.
- [ ] New logins go to an encrypted outbox. The app merges each entry one time, also after a crash during the merge.
- [ ] No process holds a file lock in the App Group while suspended. A device test suspends the app during sync and finds no system termination.
- [ ] The identity store lists usernames and sites for keyboard suggestions. The User can turn this off, because iOS holds that metadata outside the vault.
- [ ] Lock, sign-out, and vault removal update the snapshot and the identity store.
- [ ] The extension unlocks with biometrics or the master password. Peak memory stays in the budget with 5,000 items.
- [ ] Setup guides the User to the AutoFill setting and detects when it is off.
- [ ] Tests cover Safari, an app with associated domains, an app without them, a locked vault, and a stale snapshot.

## Scope and non-goals

Owns the extension target, snapshot, outbox, and bridge. Ticket 15 adds codes and ticket 16 adds passkeys. Non-goal: a custom keyboard.

## Current evidence

iOS can stop a suspended app that holds a file lock in a shared container. Vendors report an extension memory limit of about 120 MB.
