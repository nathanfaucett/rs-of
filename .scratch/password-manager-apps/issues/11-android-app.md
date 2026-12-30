# 11. Ship the Android app

Status: ready-for-agent

Blocked by: [06](06-device-unlock-and-session-protection.md), [07](07-native-storage-sync.md), [09](09-all-vaults-one-password.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User install the app on an Android phone, pair it, and use every vault offline.

## Acceptance checks

- [ ] A tracked, reproducible Android project builds from a clean checkout. `tauri android init` does not remove required changes.
- [ ] The native store and sync crates run on arm64 devices and the x86-64 emulator.
- [ ] Setup, unlock, edit, search, import, export, pairing by camera, sign-in, and both sync paths work.
- [ ] Android Keystore protects device unlock with `BiometricPrompt` and a strong biometric. A biometric enrollment change makes the key invalid.
- [ ] Secret screens block screenshots and the recent-apps preview. Android backup excludes the vault and keys.
- [ ] The app locks by policy after it goes to the background. Process death never leaves a decrypted file.
- [ ] Sync runs when the app opens and through constrained background work. The UI does not promise continuous background sync.
- [ ] The layout works at 320 px width, with the keyboard open, with large text, and with TalkBack. The system Back action works.
- [ ] CI builds the app and runs the local vault flow in an emulator. One physical device passes the pairing and sync flow.

## Scope and non-goals

Owns the Android host. State the minimum Android version in the ticket result; the initial target is Android 10. Non-goals: autofill (ticket 12) and store release (ticket 26).

## Current evidence

`apps/management` has Android settings in `tauri.conf.json` but no tracked Android project and no CI build. The installed Rust targets include Android; no Android build was attempted for this ticket.
