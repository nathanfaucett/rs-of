# 13. Lock the desktop session and clear the clipboard

Status: ready-for-agent

Blocked by: [10](10-desktop-local-vault.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A desktop User can leave the computer and trust that the vault is locked.

## Acceptance checks

- [ ] The app locks on timeout, sleep, screen lock, and user switch. Each trigger is a setting, and tests cover each supported system.
- [ ] Lock closes decrypted views, erases keys, and stops pending actions. Encrypted sync can continue.
- [ ] A copied secret clears after a set time only if the clipboard still holds it. The app marks it as sensitive where supported.
- [ ] The clipboard also clears on lock and exit under the same rule.

## Scope and non-goals

Owns desktop lock policy. Non-goal: biometric unlock.

## Current evidence

The web app locks on inactivity and does not clear the clipboard.
