# 39. Use passkeys on Android

Status: ready-for-agent

Blocked by: [29](29-android-credential-manager.md), [38](38-passkeys-extension.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User creates a passkey on Android or signs in there with a passkey from another client.

## Acceptance checks

- [ ] The credential provider creates and uses passkeys in apps and browsers.
- [ ] The caller and relying party are verified with the rules of ticket 29.
- [ ] Each use needs user verification when the request asks for it.
- [ ] A passkey created in Chrome desktop signs in on Android, and the reverse, after sync.
- [ ] One physical device passes.

## Scope and non-goals

Android 14 and later.

## Current evidence

No native Password Manager app exists.
