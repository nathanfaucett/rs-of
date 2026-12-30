# 12. Fill and save on Android

Status: ready-for-agent

Blocked by: [11](11-android-app.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User fill and save passwords in Android apps and browsers without opening Password Manager.

## Acceptance checks

- [ ] An `AutofillService` offers logins, cards, and identities in apps and browsers, with inline keyboard suggestions where supported.
- [ ] On Android 14 and later, a `CredentialProviderService` offers passwords through Credential Manager. Ticket 16 adds passkeys.
- [ ] A web fill uses a verified origin from a trusted browser list that includes the signing certificate. An unknown browser is treated as an app.
- [ ] An app fill needs an app link, a verified Digital Asset Links relation, or a saved User approval for the exact package and certificate.
- [ ] When the vault is locked, the request opens a small unlock screen and then continues the same fill.
- [ ] The User can save a new login or update an old one from the system prompt.
- [ ] The service does not start a webview for suggestions. It meets the autofill budget.
- [ ] Setup guides the User to the system setting and to the Chrome setting for a third-party autofill service. It detects when the service is not active.
- [ ] Tests cover a native login app, a WebView app, Chrome, Firefox, a lookalike package, a wrong certificate, and a cross-origin frame.

## Scope and non-goals

Owns the Kotlin services, the origin checks, and the bridge to the native store. Site matching stays in `vault-core`. Non-goal: an accessibility-service fallback.

## Current evidence

Android offers the credential provider API from version 14. Earlier versions use autofill only.
