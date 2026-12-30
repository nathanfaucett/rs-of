# 27. Fill logins in Android browsers

Status: ready-for-agent

Blocked by: [26](26-android-fill-apps.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User fills a login on a website in Chrome or Firefox on Android.

## Acceptance checks

- [ ] A web fill uses the origin only from a trusted browser list with signing certificates. An unknown browser is treated as an app.
- [ ] Setup guides the User to the Chrome setting for another autofill service.
- [ ] A cross-origin frame does not get a login for the top page.
- [ ] An app WebView does not get a website login by its own claim.
- [ ] Tests cover Chrome, Firefox, a WebView app, and a false browser.

## Scope and non-goals

Uses the native Chrome support for third-party autofill. Non-goal: compatibility mode.

## Current evidence

Chrome needs a separate User setting for a third-party service.
