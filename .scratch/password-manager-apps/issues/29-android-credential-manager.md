# 29. Offer passwords in Credential Manager

Status: ready-for-agent

Blocked by: [27](27-android-fill-browsers.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User on Android 14 or later selects a saved password in the system credential sheet.

## Acceptance checks

- [ ] A credential provider service offers and saves passwords.
- [ ] The caller is verified by package, certificate, and trusted browser origin.
- [ ] A locked vault asks for unlock and then completes the request.
- [ ] The User can enable the provider from the app, and the app shows its status.
- [ ] Earlier Android versions keep autofill.

## Scope and non-goals

Ticket 39 adds passkeys.

## Current evidence

Android offers this provider API from version 14.
