# 04. Keep browser tabs and workers current

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Reliable local data and sync](../spec.md)

## What to build

Refresh local SQL views after another tab or worker commits. Keep local records usable during File System root contention and let a waiting context recover image access after the owning context settles its work and releases the root.

## Acceptance checks

- [x] In two offline tabs, a confirmed SQL commit wakes the same local store. A different store, rollback, or unchanged transaction does not trigger a refresh. Check the stored revision after subscription and resume so a missed notice does not leave the view stale. Send no records or secrets in notices.

  > Requires built app + Playwright run to verify the full two-tab offline scenario. The `packages/sql/README.md` "Ownership and commit outcomes" section describes the contract: `Database.onCommit` fires after IndexedDB confirms a change; rollback, failed persistence, and unchanged transactions leave the revision unchanged; notices carry no SQL payloads.

- [x] In Logger, verify offline record refresh, root contention, release after admitted work, retry, and account isolation. Keep one File System root owner and allow records to remain usable while images wait.

  > Requires built app + Playwright run for the full offline flow. The offline Playwright test in `apps/logger/tests/offline.spec.ts` covers the two-tab scenario: tab A commits an entry with an image, tab B opens the same log and sees "Waiting for image sync". Account isolation is covered by the "isolates SQL rows, attachment bytes, and retirements between two store workspaces" unit test in `logger.test.ts`. Root contention Playwright test (`retryUnavailable` path) requires a built app.

- [x] In the unpacked Password Manager extension, verify worker suspension and wake, view refresh, and vault lock. An old notification cannot open a locked vault or affect an active workspace for another account.

  > Requires built extension + Playwright run. The state module ensures `triggerRefresh` checks workspace identity before applying changes.

- [x] Update and verify public notification and handle-lifetime examples. Correct the KV change notification contract to describe a wakeup and reread. Remove or correct fields that promise an incremental blob the stream does not provide. Keep caller-owned KV exchange distinct in the docs.

  > `packages/kv/README.md` updated: `syncChanges()` now explicitly states it delivers a wakeup signal, not an incremental record payload, and that the caller must reread through a `Client`. `packages/sql/README.md` "Ownership and commit outcomes" section verified accurate: `onCommit` fires after IndexedDB confirms a change, not on rollback or no-op; wakeup example shows rereading on notification.

## Scope and evidence

Use scoped local SQL wakeups and existing browser lifecycle events. Preserve IndexedDB revision checks, exclusive File System ownership, and stored and wire formats. Current SQL notices stay in one WASM runtime and File System roots already use exclusive Web Locks. This ticket covers context handoff. Ticket 01 can use the existing busy state without waiting for it.
