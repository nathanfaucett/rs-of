# 16. Create and use passkeys

Status: ready-for-agent

Blocked by: [03](03-web-and-extension-cutover.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User create a passkey once and sign in with it from any of their devices.

## Acceptance checks

- [ ] `vault-core` creates and signs WebAuthn credentials with ES256. It accepts the stored Bitwarden passkey fields and uses a constant signature counter of zero for synced passkeys.
- [ ] The authenticator data reports user verification only when the User was verified for that request.
- [ ] The extension handles create and get requests and falls back to the browser when the User declines or no passkey matches.
- [ ] The Android credential provider and the iOS extension create and use passkeys.
- [ ] The relying party ID is checked against the verified origin, including the public suffix rules. A cross-origin frame request is refused unless the page permits it.
- [ ] The User selects the account when several passkeys match. The item view lists and removes passkeys.
- [ ] A passkey created on one client signs in from each other client after sync.
- [ ] A passkey imported from a Bitwarden JSON file signs in to a test relying party.
- [ ] Tests use a real WebAuthn server library, not only fixed vectors.

## Scope and non-goals

Deliver in this order: extension, Android, iOS. The mobile checks close with tickets 12 and 14. Non-goals: passkeys that unlock the vault, attestation, and hardware-bound keys.

## Current evidence

The vault stores `fido2Credentials` and keeps them in JSON transfer. No client can sign with them.
