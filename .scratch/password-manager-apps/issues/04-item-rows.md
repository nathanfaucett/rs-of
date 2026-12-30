# 04. Protect items and vault names in the new format

Status: ready-for-agent

Blocked by: [03](03-identity-keys.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User's items and vault names stay private and cannot be moved between records without detection.

## Acceptance checks

- [ ] Item and folder encryption binds the vault, table, row ID, and key epoch. A moved row fails to decrypt.
- [ ] Vault names are encrypted. A test reads stored and synced rows and finds no vault, item, or folder name and no URL.
- [ ] Each row has a key epoch. A new vault starts at the first epoch.
- [ ] Item schemas and row validation live in `vault-core`. The replaced TypeScript is deleted.
- [ ] History validation still refuses split encrypted envelopes.
- [ ] All web, offline, extension, sync, share, and Bitwarden transfer suites pass.
- [ ] An old development vault is refused without change.

## Scope and non-goals

Completes the first `vault-core` cutover. Ticket 58 adds key rotation. No migration.

## Current evidence

Rows are encrypted without associated data. Vault names are plaintext.
