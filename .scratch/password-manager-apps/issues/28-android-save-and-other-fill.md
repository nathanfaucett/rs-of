# 28. Save logins and fill cards on Android

Status: ready-for-agent

Blocked by: [26](26-android-fill-apps.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User saves a new login and fills cards and addresses from the system interface.

## Acceptance checks

- [ ] The save prompt adds a login or updates the matched one. The old password stays in history.
- [ ] The User selects the vault and folder for a new login.
- [ ] Cards and identities fill by standard autofill hints.
- [ ] A save during lock asks for unlock and does not lose the offer.
- [ ] Web saves follow the origin rules of ticket 27 when it is complete.

## Scope and non-goals

Owns save and other item types.

## Current evidence

No native Password Manager app exists.
