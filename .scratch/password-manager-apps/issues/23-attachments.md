# 23. Store encrypted attachments

Status: ready-for-agent

Blocked by: [09](09-all-vaults-one-password.md), [KV sync 06](../../kv-sync/issues/06-storage-adapter-checkpoints-and-error-contracts.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User attach a document or a photo to an item and open it on another device.

## Acceptance checks

- [ ] The User can add, open, export, rename, and remove a file on an item. The first limit is 100 MiB for each file.
- [ ] Each file has its own random key. The item stores that key. File name, type, and size are encrypted.
- [ ] Content uses the existing `offs` File System with chunked authenticated encryption. Truncated, reordered, or replaced chunks fail.
- [ ] Sync works through Storage and direct peers and resumes after interruption.
- [ ] A device can keep files on demand. The UI shows when a file is not available offline.
- [ ] Permanent item deletion removes local content. Trash keeps it.
- [ ] Temporary plaintext files are not made where the OS can open from memory. Other cases remove the file on lock and at the next start.
- [ ] Encrypted export can include attachments. Bitwarden export states that it omits them.
- [ ] Key rotation from ticket 21 protects later file keys.

## Scope and non-goals

Owns attachment encryption, UI, and the link between items and `offs`. If ticket 21 is not complete, its check closes there. Non-goals: previews of unsafe types and inline editing.

## Current evidence

Import rejects attachment records and export omits them. Direct File System sync with more than two peers is not qualified.
