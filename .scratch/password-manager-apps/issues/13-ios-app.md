# 13. Ship the iOS app

Status: ready-for-agent

Blocked by: [06](06-device-unlock-and-session-protection.md), [07](07-native-storage-sync.md), [09](09-all-vaults-one-password.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User install the app on an iPhone or iPad, pair it, and use every vault offline.

## Acceptance checks

- [ ] A tracked, reproducible iOS project builds from a clean checkout on macOS. `tauri ios init` does not remove the extension target, entitlements, or plugin sources.
- [ ] Setup, unlock, edit, search, import, export, pairing by camera, sign-in, and both sync paths work.
- [ ] The Keychain protects device unlock with Face ID or Touch ID and the current biometric set. Items are for this device only and do not sync to iCloud.
- [ ] `services/key` gains the iOS store.
- [ ] The vault database is in the private app container, uses file protection, and is excluded from device backup.
- [ ] The app covers its content in the app switcher and locks by policy.
- [ ] The app explains the local network and camera permissions before the system prompt. Refusal leaves local use and Storage sync available.
- [ ] Sync runs in the foreground and in background refresh when iOS permits it. The UI does not promise continuous background sync.
- [ ] The layout works with safe areas, Dynamic Type, VoiceOver, and iPad split view.
- [ ] CI builds the app and runs the local vault flow in a simulator. One physical device passes the pairing and sync flow.

## Scope and non-goals

Owns the iOS host. The initial minimum is iOS 17. Non-goals: AutoFill (ticket 14) and store release (ticket 26).

## Current evidence

`services/key` has no iOS credential store. No macOS runner is used in CI now.
