# 23. Keep a local vault on Android

Status: ready-for-agent

Blocked by: [11](11-desktop-item-work.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

An Android User installs a development build and does all item work offline.

## Acceptance checks

- [ ] A tracked Android project builds from a clean checkout. Project generation does not remove necessary changes.
- [ ] The native store runs on arm64 devices and the x86-64 emulator.
- [ ] Setup, unlock, item work, import, and export work. Data survives process death and a forced stop.
- [ ] The layout works at 320 px width, with the keyboard open, large text, and TalkBack. System Back works.
- [ ] Android backup excludes the vault and keys.
- [ ] CI runs the local flow in an emulator.

## Scope and non-goals

The initial minimum is Android 10. Non-goals: sync, biometrics, and autofill.

## Current evidence

The Management app has Android settings but no tracked project or CI build. No Android build was tried.
