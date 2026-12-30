# 24. Unlock and protect the Android app

Status: ready-for-agent

Blocked by: [23](23-android-local-vault.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

An Android User unlocks with a fingerprint or face, and the app protects secrets when it is not in use.

## Acceptance checks

- [ ] Android Keystore protects device unlock with a strong biometric. An enrollment change makes the key invalid.
- [ ] The master password is necessary after restart and after a set period.
- [ ] The app locks by policy in the background.
- [ ] Secret screens block screenshots and the recent-apps preview.
- [ ] Copied secrets are marked as sensitive and clear after a set time where Android permits it.
- [ ] One physical device passes the flow.

## Scope and non-goals

Reuses the key service. Non-goal: autofill.

## Current evidence

The key service has an Android store without user presence.
