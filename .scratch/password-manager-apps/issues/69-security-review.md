# 69. Complete the security review

Status: ready-for-human

Blocked by: [20](20-desktop-direct-sync.md), [39](39-passkeys-android.md), [40](40-passkeys-ios.md), [42](42-extension-frames.md), [47](47-desktop-link-all.md), [57](57-share-native.md), [58](58-revoke-and-rotate.md), [61](61-backup-restore.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User can trust the product claim because an independent reviewer tested it.

## Acceptance checks

- [ ] The threat model matches the implemented system. Each threat links to a test or accepted risk.
- [ ] An independent reviewer covers `vault-core`, the format, pairing, sharing, rotation, extension isolation, the desktop link, and mobile autofill.
- [ ] Critical and high findings are fixed and tested again. Other findings have an owner and a public decision.
- [ ] Dependency and license checks run in CI.
- [ ] A review summary is published. Only then do the README files remove the production warning.

## Scope and non-goals

The maintainer selects the reviewer. An early format review after ticket 04 is recommended.

## Current evidence

No independent review is recorded.
