# 33. Fill logins on iOS

Status: ready-for-agent

Blocked by: [31](31-ios-session.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User fills a login in Safari and iOS apps from system AutoFill.

## Acceptance checks

- [ ] A Credential Provider Extension uses `vault-core` through a small bridge. It starts no webview.
- [ ] The app writes an encrypted snapshot to the App Group with atomic replacement. The extension never opens the app database.
- [ ] No process holds a file lock in the App Group while suspended. A physical device test confirms it.
- [ ] The extension unlocks with biometrics or the master password.
- [ ] Peak memory stays below 80 MB with 5,000 items, including Argon2id. If it does not, lower the memory cost before the format freezes.
- [ ] Keyboard suggestions list usernames and sites. The User can turn them off, because iOS holds that data outside the vault.
- [ ] Lock, vault removal, and item change update the snapshot and suggestions.
- [ ] Setup detects when AutoFill is off. Tests cover Safari, apps with and without associated domains, a locked vault, and an old snapshot.

## Scope and non-goals

Non-goals: save, codes, passkeys, and a custom keyboard.

## Current evidence

iOS can stop a suspended app that holds a lock in a shared container. Vendors report an extension limit of about 120 MB.
