# 54. Sync attachments directly

Status: ready-for-agent

Blocked by: [07](07-sync-all-vaults.md), [53](53-attachments-storage.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User without an account opens an attachment on a paired browser or extension.

## Acceptance checks

- [ ] Approved peers transfer encrypted content for authorized vaults only.
- [ ] A device can download on demand or keep all files offline.
- [ ] An interrupted transfer resumes.
- [ ] More than two peers converge.
- [ ] Files do not delay item sync.

## Scope and non-goals

Reuses direct File System sync.

## Current evidence

Direct File System sync with more than two peers is not qualified.
