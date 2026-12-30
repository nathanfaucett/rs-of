# 06. Unlock with biometrics and protect the desktop session

Status: ready-for-agent

Blocked by: [05](05-desktop-app-and-native-store.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User unlock with Touch ID, Windows Hello, or a Linux system prompt, and trust that the app locks when they leave.

## Acceptance checks

- [ ] The User can turn on device unlock after entry of the master password. It is off by default.
- [ ] The OS protects a random key that wraps the identity key. The master password is never stored.
- [ ] macOS and Windows need user presence for each unlock. Where Linux cannot bind the key to user presence, the UI states the weaker protection before opt-in.
- [ ] The master password is necessary after restart, after a set period, and after a biometric enrollment change where the OS reports one.
- [ ] The app locks on timeout, system sleep, screen lock, and user switch. Each trigger is a setting.
- [ ] Copied secrets clear from the clipboard after a set time if the clipboard still holds the same value. They are marked as sensitive where the OS supports it.
- [ ] Lock closes decrypted views, erases keys, and stops pending fills.
- [ ] If the OS store is absent or damaged, master password unlock works.
- [ ] `services/key` is reused or extended for OS storage. No second credential-store wrapper is added.

## Scope and non-goals

Owns desktop device unlock and lock policy. Tickets 11 and 13 add the Android and iOS stores.

## Current evidence

`services/key/src/secret_store.rs` supports macOS, Windows, Linux, and Android. It has no iOS store and does not require user presence. The app does not clear the clipboard now.
