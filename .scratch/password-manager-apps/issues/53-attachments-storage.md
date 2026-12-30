# 53. Attach files and sync through Storage

Status: ready-for-agent

Blocked by: [04](04-item-rows.md), [KV sync 06](../../kv-sync/issues/06-storage-adapter-checkpoints-and-error-contracts.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A signed-in web User attaches a file to an item and opens it in another browser.

## Acceptance checks

- [ ] The User adds, opens, exports, renames, and removes a file. The first limit is 100 MiB for each file.
- [ ] Each file has a random key that the item stores. Name, type, and size are encrypted.
- [ ] Chunks use authenticated encryption. Truncated, reordered, or replaced chunks fail.
- [ ] Content uses the existing File System context and works offline.
- [ ] An interrupted transfer resumes. The item shows when content is not available.
- [ ] Trash keeps content. Permanent deletion removes local content.
- [ ] Shared vault members can open attachments under their access.
- [ ] Bitwarden export states that it omits attachments.

## Scope and non-goals

Owns the format and web UI. Non-goals: previews of unsafe types and inline editing.

## Current evidence

Import rejects attachment records and export omits them.
