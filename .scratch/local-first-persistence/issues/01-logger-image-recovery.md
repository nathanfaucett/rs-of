# 01. Make Logger images recoverable

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable local data and sync](../spec.md)

## What to build

Let Logger users resume interrupted image removal and tell which images can open offline. The existing status and image placeholder must reflect both records and bytes for signed-in and direct sync.

## Acceptance checks

- [ ] SQL removal hides the image and keeps its cleanup intent until the File System retires the immutable path. Restart between either operation and its acknowledgement. Retry finishes safely even if the path was absent or already retired.
- [ ] An older Replica cannot restore the removed image after reconciliation. Cleanup stays in the workspace that queued it and leaves unrelated images readable.
- [ ] When records arrive before bytes, entries stay usable and Logger identifies pending content. A blocked root or failed read shows an actionable state. Cached content still opens offline. Combined completion requires both record and image exchange for the active target. Retired callbacks cannot change the active view.
- [ ] Use Logger's offline, real-Node, and direct Chromium flows. Cover interrupted retirement, recovery, missing or failed content, and an account or Room switch.
- [ ] Verify the documented SDK path from local open and consent through Resource binding, status, and awaited detach before close. Correct the File System metadata checkpoint and content receipt docs against the owner contract.

## Scope and evidence

Logger owns the paired SQL and File System workflow. Reuse existing retirement, content checks, and sync outcomes. Keep persisted and wire formats. Current removal clears its SQL intent before File System retirement, and direct status only reflects the record exchange. General root handoff is covered by ticket 04. This ticket can report the existing busy outcome independently.
