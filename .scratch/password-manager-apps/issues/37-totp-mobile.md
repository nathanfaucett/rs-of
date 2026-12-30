# 37. Fill TOTP codes on mobile

Status: ready-for-agent

Blocked by: [27](27-android-fill-browsers.md), [33](33-ios-fill.md), [35](35-totp-view.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User fills a code on Android and iOS after the password.

## Acceptance checks

- [ ] Android autofill offers codes in verified apps and browsers.
- [ ] The iOS extension offers codes on iOS 18 and later. If iOS supplies no site, the User selects from a list.
- [ ] Camera scan adds a TOTP secret on both systems.
- [ ] One physical device passes on each system.

## Scope and non-goals

Earlier iOS versions use copy.

## Current evidence

Developers report that iOS 18 sometimes supplies no service identifier for codes.
