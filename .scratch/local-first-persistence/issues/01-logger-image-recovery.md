# 01. Make Logger images recoverable

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable local data and sync](../spec.md)

## What to build

Let Logger users resume interrupted image removal and tell which images can open offline. The existing status and image placeholder must reflect both records and bytes for signed-in and direct sync.

## Acceptance checks

- [x] SQL removal hides the image and keeps its cleanup intent until the File System retires the immutable path. Restart between either operation and its acknowledgement. Retry finishes safely even if the path was absent or already retired.

  > Production Chromium passed removal, restart while the root was locked, and cleanup after release. The focused store test also retries a path that was already retired.

- [x] An older Replica cannot restore the removed image after reconciliation. Cleanup stays in the workspace that queued it and leaves unrelated images readable.

  > Focused Chromium store tests passed deletion and concurrent edit reconciliation, preservation of unrelated edits, and isolation of image paths across workspaces.

- [x] When records arrive before bytes, entries stay usable and Logger identifies pending content. A blocked root or failed read shows an actionable state. Cached content still opens offline. Combined completion requires both record and image exchange for the active target. Retired callbacks cannot change the active view.

  > Offline Chromium covers root contention, recovery, and cached image reads. The real-Node test verifies that records stay usable while image bytes are pending and that combined status reaches Synced after both exchanges. The Logger application-state tests cover retired callbacks.

- [x] Use Logger's offline, real-Node, and direct Chromium flows. Cover interrupted retirement, recovery, missing or failed content, and an account or Room switch.

  > The Logger offline and device suites passed, including interrupted retirement, image delivery after reconnect, and Room replacement. The real-Node test passed interrupted restore and offline merge. The direct transport now releases stalled handshakes. Cloud SQL retries when a local write changes the revision before publication.

- [x] Verify the documented SDK path from local open and consent through Resource binding, status, and awaited detach before close. Correct the File System metadata checkpoint and content receipt docs against the owner contract.

  > The workspace example compiles against built declarations. SDK checks cover Resource binding, late status after login replacement, and awaited detach. The File System contract describes the metadata checkpoint and the receipt for each content exchange.

## Scope and evidence

Logger owns the paired SQL and File System workflow. Reuse existing retirement, content checks, and sync outcomes. Keep persisted and wire formats. SQL retains the intent until File System retirement. Direct status combines the record and image exchanges. General root handoff is covered by ticket 04. This ticket can report the existing busy outcome independently.
