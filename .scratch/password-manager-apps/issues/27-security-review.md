# 27. Complete an independent security review

Status: ready-for-human

Blocked by: [02](02-vault-core-and-vault-format.md), [08](08-native-direct-sync.md), [09](09-all-vaults-one-password.md), [16](16-passkeys.md), [19](19-extension-desktop-link.md), [20](20-account-free-sharing.md), [21](21-share-management-and-key-rotation.md), [24](24-backup-and-recovery.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User trust the product claim because reviewers outside the project tested it.

## Acceptance checks

- [ ] The threat model matches the implemented system.
- [ ] An internal review checks each threat and links it to a test or an accepted risk.
- [ ] An independent reviewer covers `vault-core`, the vault format, pairing, sharing, key rotation, extension isolation, the desktop link, and mobile autofill.
- [ ] All critical and high findings are fixed and tested again. Other findings have an owner and a public decision.
- [ ] Dependency and license checks run in CI. The cryptography dependencies are listed with versions.
- [ ] A summary of the review is published.
- [ ] Only then do the README files remove the statement that this is not a qualified production password manager.

## Scope and non-goals

The maintainer selects and pays the reviewer. Start contact during phase C. An early format review after ticket 02 is recommended, because a format change costs more after the first release.

## Current evidence

No independent review is recorded in this repository.
