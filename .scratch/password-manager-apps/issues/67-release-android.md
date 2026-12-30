# 67. Release Android

Status: ready-for-human

Blocked by: [25](25-android-sync.md), [27](27-android-fill-browsers.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User installs a signed Android beta.

## Acceptance checks

- [ ] CI makes a signed bundle for a Play testing track and a signed APK.
- [ ] The app link and trusted certificate records match the release keys.
- [ ] The Play privacy and autofill declarations match actual behavior.
- [ ] An update keeps the vault, device unlock, pairing, and autofill setting.

## Scope and non-goals

The maintainer owns the Google account, keys, and the first manual upload.

## Current evidence

No native Password Manager app exists.
