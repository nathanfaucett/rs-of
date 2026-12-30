# 19. Pair desktop with a browser

Status: ready-for-agent

Blocked by: [08](08-move-identity.md), [10](10-desktop-local-vault.md), [18](18-rust-webrtc-prototype.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User pairs the desktop app with a browser, sees the same device code on both, and later removes a device.

## Acceptance checks

- [ ] A reusable Rust crate implements Room presence, signed invitations, and approvals with no wire change. Shared vectors cover signatures and Room IDs.
- [ ] Pairing works by link, QR display, and typed code, in both directions.
- [ ] The encrypted identity transfers under the rules of ticket 08.
- [ ] The device key is in the OS credential store.
- [ ] Removal closes the connection and refuses later attempts.
- [ ] An invitation expires and works one time.

## Scope and non-goals

Owns native pairing. Ticket 20 transfers vault data.

## Current evidence

The protocol exists only in the browser SDK and the signaling service.
