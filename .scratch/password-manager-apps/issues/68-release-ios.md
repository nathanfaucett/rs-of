# 68. Release iOS

Status: ready-for-human

Blocked by: [32](32-ios-sync.md), [34](34-ios-save.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User installs the iOS beta from TestFlight.

## Acceptance checks

- [ ] CI makes a signed app and extension from a tag.
- [ ] App Group, AutoFill, and associated domain entitlements work in the release build.
- [ ] Privacy and encryption export answers match actual behavior.
- [ ] An update keeps the vault, device unlock, pairing, and AutoFill setting.

## Scope and non-goals

The maintainer owns the Apple account, agreements, and submission.

## Current evidence

No native Password Manager app exists.
