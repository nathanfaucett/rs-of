# 15. Unlock through the Linux system prompt

Status: ready-for-agent

Blocked by: [13](13-desktop-session-protection.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A Linux User can opt in to unlock through the desktop's system authentication.

## Acceptance checks

- [ ] The app uses system authentication and the desktop secret store.
- [ ] The UI states that the protection is weaker when the stored key is not bound to user presence. The User accepts this first.
- [ ] The feature is not offered when a necessary service is absent.
- [ ] The restart, period, and fallback rules match ticket 14.

## Scope and non-goals

Non-goal: a custom biometric driver.

## Current evidence

The key service supports the Linux desktop secret store.
