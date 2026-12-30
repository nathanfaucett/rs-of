# 14. Unlock with Touch ID and Windows Hello

Status: ready-for-agent

Blocked by: [12](12-desktop-macos-windows.md), [13](13-desktop-session-protection.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A macOS or Windows User unlocks without typing the master password each time.

## Acceptance checks

- [ ] Device unlock is off by default and needs the master password to turn on.
- [ ] The OS protects a random key that wraps the identity. The master password is never stored.
- [ ] Each unlock needs user presence.
- [ ] The master password is necessary after restart, after a set period, and after a biometric enrollment change where the OS reports it.
- [ ] Master password unlock works when the OS store is absent or damaged.
- [ ] The existing key service is extended. No second credential-store wrapper is added.
- [ ] A physical device passes the flow on each system.

## Scope and non-goals

Owns device unlock on two systems. Ticket 15 covers Linux.

## Current evidence

The key service stores secrets on both systems but does not require user presence.
