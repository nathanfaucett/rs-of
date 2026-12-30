# 31. Unlock and protect the iOS app

Status: ready-for-agent

Blocked by: [30](30-ios-local-vault.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

An iOS User unlocks with Face ID or Touch ID, and the app hides secrets when it is not in use.

## Acceptance checks

- [ ] The key service gains an iOS store. Its entry needs the current biometric set, stays on this device, and does not sync to iCloud.
- [ ] The master password is necessary after restart and after a set period.
- [ ] The app covers its content in the app switcher and locks by policy.
- [ ] Copied secrets are local to the device and expire.
- [ ] One physical device passes the flow.

## Scope and non-goals

Non-goal: AutoFill.

## Current evidence

The key service has no iOS store.
