# Efficient filesystem sync

Status: ready-for-agent

## Problem Statement

Signed-in filesystem sync walks the directory tree each round. A first attachment or explicit verification also opens a separate, serial session for each file. The direct peer path has a separate tree walk. Many small files and frequent small edits can make these costs dominate.

## Solution

Use the filesystem owner's reconciliation results or existing change information to find the Content Revisions that need work. Make a steady-state one-file edit cost work proportional to the changed files. Bound the cost of initial sync while keeping the existing attachment entry points.

## User Stories

1. As a Logger User, I want one new image to sync quickly, so that an old library does not slow each new entry.
2. As a User restoring a large library, I want downloads to use modest memory and recover after a lost connection.
3. As an application developer, I want to attach one filesystem handle, so that I do not have to keep a file queue or a record of remote revisions.

## Implementation Decisions

- Keep revision identity, change discovery, metadata merge, and content validation in the filesystem owner. Keep admission, transport, and scheduling in the existing adapters. Reuse the same owner mechanism for Storage and direct peer sync where both can use it.
- Preserve a bounded full reconciliation path for first use, explicit verification, or missing change state. Reconcile actual state after a restart or an interrupted round. Directory moves, deletes, and replacement revisions must invalidate affected work.
- Measure per-file session setup on initial and changed-file workloads. If it dominates, use bounded batches or reuse an authorized connection. Keep file-level revision checks and completion evidence. Limit bytes in flight as well as the number of transfers.
- Keep existing app entry points and local formats. If measurements require a wire change, replace the affected protocol, update both peers together, and reject incompatible peers. No legacy path.

## Testing Decisions

- Extend the existing filesystem and Logger browser sync tests. Compare a no-change round, one changed image in a large tree, a first restore with many small files, and the existing large-byte corpus. Record tree entries visited, sessions, bytes, time, and peak memory.
- A no-change steady-state round opens no file content sessions. A one-file round avoids a full tree walk and transfers only the required Content Revision. Test concurrent replacement, rename and delete, an interrupted transfer, and a restart with missing change state. Verify actual file bytes and that obsolete content never becomes current.

## Out of Scope

A new object store, cross-Resource deduplication, and native Residency policy.

## Further Notes

Advances [M4](../../docs/goal.md#m4--additional-resource-and-client-support). Existing Chromium corpus coverage exercises byte volume. It does not establish a low cost for many small files. Preserve the contract from [Logger sync status](../logger-sync-status/spec.md).
