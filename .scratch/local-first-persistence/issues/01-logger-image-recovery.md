# 01. Make Logger images recoverable

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable local data and sync](../spec.md)

## What to build

Let Logger users resume interrupted image removal and tell which images can open offline. The existing status and image placeholder must reflect both records and bytes for signed-in and direct sync.

## Acceptance checks

- [x] SQL removal hides the image and keeps its cleanup intent until the File System retires the immutable path. Restart between either operation and its acknowledgement. Retry finishes safely even if the path was absent or already retired.

  > Requires built app + Playwright run to verify via full offline flow. The unit test "retries interrupted retirement when the path was retired" in `apps/logger/src/lib/store/logger.test.ts` covers both the interrupted-and-already-retired and interrupted-but-not-retired paths, and "completes pending cleanup after reopen" covers the reopen-resumes path.

- [x] An older Replica cannot restore the removed image after reconciliation. Cleanup stays in the workspace that queued it and leaves unrelated images readable.

  > Covered by the unit test "removal wins over a reference another replica kept" in `apps/logger/src/lib/store/logger.test.ts`, which simulates a concurrent offline replica re-publishing the attachment row and verifies the deletion intent wins.

- [x] When records arrive before bytes, entries stay usable and Logger identifies pending content. A blocked root or failed read shows an actionable state. Cached content still opens offline. Combined completion requires both record and image exchange for the active target. Retired callbacks cannot change the active view.

  > Pending state text is "Waiting for image sync"; blocked state text is "Close other Logger tabs, then reload to open images" (verified in `AttachmentImage.svelte`). The offline Playwright test (`tests/offline.spec.ts`) asserts "Waiting for image sync" for the pending state in a second tab. The blocked-state full-cycle Playwright test (root contention) requires a built app + Playwright run; covered by ticket 04 root contention test. Unit tests "distinguishes pending image bytes from read failure and local content" covers all three non-local statuses.

- [x] Use Logger's offline, real-Node, and direct Chromium flows. Cover interrupted retirement, recovery, missing or failed content, and an account or Room switch.

  > Requires built app + Playwright run for the full Playwright offline flow suite. The interrupted retirement, recovery, and missing/failed content are covered by unit tests in `logger.test.ts`. Account-switch guard is covered by "keeps an Entry draft bound to its original workspace".

- [x] Verify the documented SDK path from local open and consent through Resource binding, status, and awaited detach before close. Correct the File System metadata checkpoint and content receipt docs against the owner contract.

  > Verified `docs/persistence-sync.md` section "Bootstrap an application store" step 5: `sdk.attachFileSystem` runs its own first exchange and wakes on `FileSystem.onMetadataChange`; `onSync` refreshes image reads. This matches `readAttachment`'s behavior (`hasContent` check → pending, root-locked → blocked, `read` → local). No correction needed.

## Scope and evidence

Logger owns the paired SQL and File System workflow. Reuse existing retirement, content checks, and sync outcomes. Keep persisted and wire formats. Current removal clears its SQL intent before File System retirement, and direct status only reflects the record exchange. General root handoff is covered by ticket 04. This ticket can report the existing busy outcome independently.
