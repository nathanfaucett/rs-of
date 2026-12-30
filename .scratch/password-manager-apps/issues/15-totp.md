# 15. Generate and fill TOTP codes

Status: ready-for-agent

Blocked by: [03](03-web-and-extension-cutover.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User keep the second-factor code with the login and use it on every client.

## Acceptance checks

- [ ] `vault-core` generates codes from an `otpauth://` URI or a Base32 secret. It supports SHA-1, SHA-256, SHA-512, 6 to 8 digits, and other periods. It passes the RFC 6238 vectors.
- [ ] The login editor adds, replaces, and removes a TOTP secret. The secret is masked by default.
- [ ] The User can scan a QR code with a camera or from an image. The extension can scan the visible tab after a User action.
- [ ] The item view shows the code, the time left, and a copy action.
- [ ] The extension fills a detected one-time-code field. After a password fill, it can copy the code if the User turned this on.
- [ ] Android autofill and the iOS one-time-code provider (iOS 18 and later) offer codes for the matched site when tickets 12 and 14 are complete.
- [ ] Import and export keep the original value, including an unsupported one. An unsupported value shows a clear message.
- [ ] The UI explains that a password and its code in one vault are a weaker second factor.

## Scope and non-goals

The first delivery covers web, extension, and desktop. The mobile check closes with tickets 12 and 14. Non-goals: HOTP and a separate authenticator app.

## Current evidence

The Bitwarden transfer keeps TOTP values, but the editor does not show them and no code is generated.
