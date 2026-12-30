# 35. Show and copy TOTP codes

Status: ready-for-agent

Blocked by: [04](04-item-rows.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User adds a TOTP secret to a login and copies the current code.

## Acceptance checks

- [ ] `vault-core` accepts an `otpauth://` URI or Base32 secret. It supports SHA-1, SHA-256, SHA-512, 6 to 8 digits, and other periods.
- [ ] RFC 6238 vectors pass on native and WASM builds.
- [ ] The editor adds, replaces, and removes the masked secret. The item view shows the code, time left, and copy action.
- [ ] Import and export keep the original value. An unsupported value shows a clear message.
- [ ] The UI explains the risk of a password and its code in one vault.

## Scope and non-goals

Shared UI, so native apps receive it. Non-goals: HOTP and fill.

## Current evidence

TOTP values are preserved in transfer but not shown or used.
