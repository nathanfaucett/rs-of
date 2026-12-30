# 38. Create and use passkeys in the extension

Status: ready-for-agent

Blocked by: [04](04-item-rows.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A Chrome User creates a passkey, syncs it, and signs in from another browser profile.

## Acceptance checks

- [ ] `vault-core` creates and signs ES256 credentials. Synced passkeys use a counter of zero.
- [ ] The response reports user verification only when it occurred for that request.
- [ ] The relying party ID is checked against the origin and public suffix rules. A cross-origin frame needs page permission.
- [ ] The User selects an account when several match. Decline or no match falls back to the browser.
- [ ] The item view lists and removes passkeys.
- [ ] A passkey from a Bitwarden JSON file signs in.
- [ ] Tests use a real WebAuthn server library.

## Scope and non-goals

Non-goals: unlock of the vault with a passkey, attestation, and hardware-bound keys.

## Current evidence

The vault stores imported passkeys but no client signs with them.
