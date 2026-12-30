# 26. Fill logins in Android apps

Status: ready-for-agent

Blocked by: [24](24-android-session.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User fills a login in an Android app without opening Password Manager.

## Acceptance checks

- [ ] An autofill service offers matching logins, with inline keyboard suggestions where supported.
- [ ] A match needs a verified app link relation or a saved User approval for the exact package and signing certificate.
- [ ] A locked vault opens a small unlock screen and then continues the same fill.
- [ ] The service starts no webview.
- [ ] Setup opens the system setting and detects an inactive service.
- [ ] Tests include a native login app, a lookalike package, and a wrong certificate.

## Scope and non-goals

Site and app rules live in `vault-core`. Non-goals: browsers, save, and an accessibility service.

## Current evidence

No native Password Manager app exists.
